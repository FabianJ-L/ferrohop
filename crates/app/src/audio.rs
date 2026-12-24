//! Plays one song at a time.

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use ferrohop_render::Error;

/// Decoded song: stereo samples and how many of them there are per second.
pub struct Song {
    samples: Vec<[i16; 2]>,
    rate: f64,
}

impl Song {
    pub fn load(path: &Path) -> Result<Arc<Self>, Error> {
        let mut decoder = minimp3_fixed::Decoder::new(std::io::Cursor::new(std::fs::read(path)?));
        let mut samples = Vec::new();
        let mut rate = 0;
        loop {
            match decoder.next_frame() {
                Ok(frame) if frame.channels > 0 => {
                    rate = frame.sample_rate;
                    let one = |c: &[i16]| [c[0], c[c.len().min(2) - 1]];
                    samples.extend(frame.data.chunks_exact(frame.channels).map(one));
                }
                Ok(_) => {}
                Err(minimp3_fixed::Error::Eof) => break,
                Err(minimp3_fixed::Error::SkippedData) => {}
                Err(e) => return Err(format!("{}: {e}", path.display()).into()),
            }
        }
        if rate <= 0 {
            return Err(format!("{}: not an MP3 file", path.display()).into());
        }
        Ok(Arc::new(Self { samples, rate: f64::from(rate) }))
    }

    /// Value between two samples, or `None` after the end.
    fn at(&self, seconds: f64) -> Option<[f32; 2]> {
        let place = seconds.max(0.0) * self.rate;
        let i = place as usize;
        let (a, b) = (self.samples.get(i)?, self.samples.get(i + 1)?);
        let part = place.fract() as f32;
        let mix = |c: usize| {
            let (a, b) = (f32::from(a[c]), f32::from(b[c]));
            (a + (b - a) * part) / 32768.0
        };
        Some([mix(0), mix(1)])
    }
}

#[derive(Default)]
struct State {
    song: Option<Arc<Song>>,
    /// Seconds since the start of the song.
    position: f64,
    playing: bool,
    looping: bool,
    volume: f32,
    /// Volume right now. Follows slowly, so that nothing clicks.
    current: f32,
}

impl State {
    fn fill(&mut self, out: &mut [f32], channels: usize, rate: f64) {
        for frame in out.chunks_mut(channels) {
            let target = if self.playing { self.volume } else { 0.0 };
            self.current += (target - self.current).clamp(-0.002, 0.002);
            let mut sample = [0.0; 2];
            if self.current > 0.0
                && let Some(song) = &self.song
            {
                match song.at(self.position) {
                    Some(s) => sample = s,
                    None if self.looping => self.position = 0.0,
                    None => {}
                }
                self.position += 1.0 / rate;
            }
            for (i, value) in frame.iter_mut().enumerate() {
                *value = match channels {
                    1 => (sample[0] + sample[1]) / 2.0,
                    _ => sample.get(i).copied().unwrap_or(0.0),
                } * self.current;
            }
        }
    }
}

pub struct Audio {
    state: Arc<Mutex<State>>,
    /// Plays as long as it exists.
    _stream: Option<cpal::Stream>,
}

impl Audio {
    /// Without a working sound device everything stays silent.
    pub fn new(volume: f32) -> Self {
        let state = Arc::new(Mutex::new(State { volume, ..Default::default() }));
        let stream = open(state.clone());
        if let Err(e) = &stream {
            eprintln!("no sound: {e}");
        }
        Self { state, _stream: stream.ok() }
    }

    fn change(&self, f: impl FnOnce(&mut State)) {
        f(&mut self.state.lock().unwrap_or_else(PoisonError::into_inner));
    }

    pub fn play(&self, song: Option<Arc<Song>>, position: f64, looping: bool) {
        self.change(|s| {
            s.current = 0.0;
            (s.song, s.position, s.looping, s.playing) = (song, position, looping, true);
        });
    }

    pub fn pause(&self) {
        self.change(|s| s.playing = false);
    }

    pub fn resume(&self) {
        self.change(|s| s.playing = true);
    }

    pub fn set_volume(&self, volume: f32) {
        self.change(|s| s.volume = volume);
    }

    /// Jumps to a position, but only if the song is clearly somewhere else.
    pub fn follow(&self, position: f64) {
        self.change(|s| {
            if (s.position - position).abs() > 0.08 {
                s.position = position;
            }
        });
    }
}

fn open(state: Arc<Mutex<State>>) -> Result<cpal::Stream, Error> {
    let device = cpal::default_host().default_output_device().ok_or("no output device")?;
    let config = device.default_output_config()?;
    let (channels, rate) = (usize::from(config.channels()), f64::from(config.sample_rate()));
    let mut config: cpal::StreamConfig = config.into();
    config.buffer_size = cpal::BufferSize::Default;
    let stream = device.build_output_stream(
        config,
        move |out: &mut [f32], _: &_| {
            state.lock().unwrap_or_else(PoisonError::into_inner).fill(out, channels, rate);
        },
        |e| eprintln!("sound: {e}"),
        None,
    )?;
    stream.play()?;
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plays_at_the_right_speed_and_stops_at_the_end() {
        let samples = (0..1000).map(|i| [i * 10, -i * 10]).collect();
        let song = Arc::new(Song { samples, rate: 1000.0 });
        let mut state = State {
            song: Some(song),
            playing: true,
            volume: 1.0,
            current: 1.0,
            ..Default::default()
        };
        // Half a second at a different rate.
        let mut out = vec![0.0; 2 * 1000];
        state.fill(&mut out, 2, 2000.0);
        assert!((state.position - 0.5).abs() < 1e-6);
        assert!((out[1998] - 4995.0 / 32768.0).abs() < 1e-3 && out[1999] == -out[1998]);
        state.fill(&mut vec![0.0; 4000], 2, 2000.0);
        state.fill(&mut out, 2, 2000.0);
        assert!(out.iter().all(|v| *v == 0.0));
    }
}
