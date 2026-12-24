use ferrohop_level::*;

const LEVEL: &str = "kS38,1_40_2_125_3_255_6_1000_7_1|1_255_2_0_3_10_5_1_6_3_7_0.5_9_1000,kA2,1,kA4,0;\
1,1,2,15,3,15,21,3,24,7;\
1,8,2,45.5,3,-15,4,1,6,90,32,0.5,57,1.42.51;\
1,901,2,75,3,0,51,42,10,1.5;";

#[test]
fn parses_settings_colors_and_objects() {
    let level = Level::parse(LEVEL);
    assert_eq!(level.skipped, 0);
    assert_eq!(level.settings["kA2"], "1");
    assert_eq!(level.colors[&1000].rgb, [40, 125, 255]);
    let c = level.colors[&3];
    assert_eq!((c.opacity, c.blending, c.copies), (0.5, true, Some(1000)));

    let [block, spike, trigger] = &level.objects[..] else { panic!("expected three objects") };
    assert_eq!((block.id, block.main_color, block.z_layer), (1, Some(3), Some(7)));
    assert_eq!((spike.x, spike.y, spike.rotation), (45.5, -15.0, 90.0));
    assert_eq!((spike.flip_x, spike.scale_x, spike.scale_y), (true, 0.5, 0.5));
    assert_eq!(spike.groups, [1, 42, 51]);
    assert_eq!(trigger.property(51), Some("42"));
    assert_eq!(level.length(), 75.0);
}

#[test]
fn separate_axis_scales_override_the_common_scale() {
    let level = Level::parse(";1,1,2,0,3,0,32,2,128,3,129,0.5;");
    assert_eq!((level.objects[0].scale_x, level.objects[0].scale_y), (3.0, 0.5));
}

#[test]
fn counts_broken_objects_and_keeps_the_rest() {
    let level = Level::parse("kA2,0;1,1,2,x,3,0;2,5,3,5;1,1,2,inf,3,0;1,1,2,30,3,0;");
    assert_eq!((level.objects.len(), level.skipped), (1, 3));
}

#[test]
fn reads_every_supported_format() {
    let packed = encode_level_string(LEVEL);
    let gmd = format!(
        "<?xml version=\"1.0\"?><plist><dict><k>k2</k><s>A &amp; B&#33;</s><k>k4</k><s>{packed}</s></dict></plist>"
    );
    let save = encode_save(&format!(
        "<plist><dict><k>LLM_01</k><d><k>_isArr</k><t /><k>k_0</k><d><k>k2</k><s>One</s><k>k4</k><s>{packed}</s></d>\
         <k>k_1</k><d><k>k4</k><s>{LEVEL}</s><k>k2</k><s>Two</s></d></d></dict></plist>"
    ));
    let expected = Level::parse(LEVEL);
    for (bytes, names) in [
        (LEVEL.as_bytes(), vec![""]),
        (packed.as_bytes(), vec![""]),
        (gmd.as_bytes(), vec!["A & B!"]),
        (&save, vec!["One", "Two"]),
    ] {
        let levels = read_levels(bytes).unwrap();
        assert_eq!(levels.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), names);
        assert!(levels.iter().all(|l| l.parse().unwrap() == expected));
    }
}

#[test]
fn ignores_leftover_bytes_after_the_end() {
    let mut bytes = encode_level_string(LEVEL).into_bytes();
    bytes.extend(b"\0\xcd\xcd");
    assert_eq!(read_levels(&bytes).unwrap()[0].parse().unwrap(), Level::parse(LEVEL));
}

#[test]
fn accepts_default_colors_and_start_positions() {
    let level = Level::parse(";1,1,2,30,3,0,21,-1,22,0;1,31,2,60,3,0,155,1,kA2,0,kA4,1;");
    assert_eq!((level.objects.len(), level.skipped), (2, 0));
    assert_eq!((level.objects[0].main_color, level.objects[0].detail_color), (None, None));
    assert_eq!(level.objects[1].property(155), Some("1"));
}

#[test]
fn does_not_return_account_data() {
    let save =
        encode_save("<plist><dict><k>GJA_002</k><s>secret</s><k>k2</k><s>x</s></dict></plist>");
    assert!(read_levels(&save).unwrap().is_empty());
}

#[test]
fn broken_input_is_an_error_not_a_crash() {
    for bytes in [&b""[..], b"hello", b"<d><k>k4</k>", b"H4sIgarbage!", b"\xff\xfe\x00;"] {
        assert!(
            read_levels(bytes)
                .and_then(|l| l.iter().map(LevelEntry::parse).collect::<Result<Vec<_>, _>>())
                .is_err()
        );
    }
    // Cut a valid file at every position: must never panic.
    let save = encode_save(&format!("<d><k>k4</k><s>{LEVEL}</s></d>"));
    for end in 0..save.len() {
        let _ = read_levels(&save[..end]);
    }
}
