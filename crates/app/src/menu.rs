//! List of levels to choose from.

use ferrohop_render::{Assets, Camera, VIEW_HEIGHT, View};

use crate::draw::{Align, GREEN, GREY, Painter, WHITE, YELLOW};
use crate::library::{Item, Progress, Support};

const ROW: f32 = 27.0;
const ROWS: usize = 8;
/// Middle of the first row, measured from the top of the screen.
const FIRST: f32 = 78.0;
const WIDTH: f32 = 440.0;

#[derive(Default)]
pub struct Menu {
    pub selected: usize,
    first: usize,
    pub message: String,
}

impl Menu {
    pub fn select(&mut self, step: isize, count: usize) {
        self.selected = self.selected.saturating_add_signed(step).min(count.saturating_sub(1));
        self.first = self.first.clamp((self.selected + 1).saturating_sub(ROWS), self.selected);
        self.message.clear();
    }

    /// Number of the level at a place on the screen, given from 0 to 1.
    pub fn at(&self, (x, y): (f32, f32), aspect: f32, count: usize) -> Option<usize> {
        let from_middle = (x - 0.5) * VIEW_HEIGHT * aspect;
        let row = (y * VIEW_HEIGHT - FIRST) / ROW + 0.5;
        let inside = from_middle.abs() < WIDTH / 2.0 && (0.0..ROWS as f32).contains(&row);
        let number = self.first + row.max(0.0) as usize;
        (inside && number < count).then_some(number)
    }

    pub fn with_view<T>(
        &self,
        assets: &Assets,
        items: &[Item],
        support: &[Option<Support>],
        progress: &Progress,
        time: f32,
        f: impl FnOnce(&View) -> T,
    ) -> T {
        let camera = Camera { x: time * 60.0, y: VIEW_HEIGHT / 2.0 - 40.0 };
        let (x, top) = (camera.x, camera.y + VIEW_HEIGHT / 2.0);
        let mut out = Painter::new(assets);
        out.text("ferrohop", (x, top - 28.0), 42.0, Align::Middle, YELLOW);
        for (row, (i, item)) in items.iter().enumerate().skip(self.first).take(ROWS).enumerate() {
            let y = top - FIRST - ROW * row as f32;
            let chosen = i == self.selected;
            let back = if chosen { [0.1, 0.5, 0.9, 0.85] } else { [0.0, 0.0, 0.0, 0.45] };
            out.rect((x, y), (WIDTH, ROW - 3.0), back);
            let left = x - WIDTH / 2.0 + 10.0;
            let name: String = item.name.chars().take(26).collect();
            out.text(&name, (left, y), 17.0, Align::Left, WHITE);

            let record = progress.get(&item.key);
            let right = x + WIDTH / 2.0 - 10.0;
            let color = if record.normal == 100 { GREEN } else { WHITE };
            let best = format!("{}%", record.normal);
            out.text(&best, (right, y), 15.0, Align::Right, color);
            let note = match support.get(i).copied().flatten() {
                Some(s) if s.platformer => "platformer".to_owned(),
                Some(s) if s.incomplete() => format!("{:.0}% drawn", s.known * 100.0),
                _ if record.practice > 0 => format!("practice {}%", record.practice),
                _ if !item.creator.is_empty() => {
                    format!("by {}", item.creator.chars().take(14).collect::<String>())
                }
                _ => String::new(),
            };
            out.text(&note, (right - 60.0, y), 10.0, Align::Right, GREY);
        }
        let help = if self.message.is_empty() {
            "Enter - play   Up/Down - choose   +/- volume   V - vsync   Esc - quit"
        } else {
            &self.message
        };
        out.text(help, (x, top - VIEW_HEIGHT + 24.0), 10.0, Align::Middle, WHITE);
        let note = "Unofficial fan project. Not affiliated with RobTop Games.";
        out.text(note, (x, top - VIEW_HEIGHT + 10.0), 7.0, Align::Middle, GREY);
        f(&View { front: &out.sprites, ..View::new(camera) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_selection_visible_and_finds_clicked_rows() {
        let mut menu = Menu::default();
        menu.select(10, 30);
        assert_eq!((menu.selected, menu.first), (10, 11 - ROWS));
        assert_eq!(menu.at((0.5, FIRST / VIEW_HEIGHT), 1.6, 30), Some(menu.first));
        assert_eq!(menu.at((0.01, FIRST / VIEW_HEIGHT), 1.6, 30), None);
        assert_eq!(menu.at((0.5, 0.01), 1.6, 30), None);
        menu.select(-100, 30);
        assert_eq!((menu.selected, menu.first), (0, 0));
        menu.select(100, 0);
        assert_eq!(menu.selected, 0);
    }
}
