use maimai_mcp::core::calc::{compute_rate, compute_rating, dx_star};
use maimai_mcp::core::clients::divingfish::{binding_label, extract_confirmation_code, token_subject};
use maimai_mcp::core::clients::lxns::extract_authorization_code;
use maimai_mcp::core::constants::{badge_map, cb_sync_map, plate_cn, rank_map, version_map};
use maimai_mcp::core::models::{Difficulty, Notes, Service, Song, Theme, User};
use maimai_mcp::core::music::{Filter, MaiData};
use maimai_mcp::util::{Rng, civil_from_days, column_width, ellipsis, py_float, py_round};

#[test]
fn rating_matches_upstream() {
    assert_eq!(compute_rating(13.7, 100.5), 308);
    assert_eq!(compute_rating(13.7, 101.0), 308);
    assert_eq!(compute_rating(14.0, 100.0), 302);
    assert_eq!(compute_rating(10.0, 40.0), 28);
    assert_eq!(compute_rate(100.5), "SSSp");
    assert_eq!(compute_rate(99.0), "SS");
    assert_eq!(compute_rate(98.5), "Sp");
    assert_eq!(compute_rate(97.0), "S");
    assert_eq!(compute_rate(49.9), "D");
    assert_eq!(dx_star(84.9), 0);
    assert_eq!(dx_star(97.0), 5);
}

#[test]
fn python_formatting() {
    assert_eq!(py_float(180.0), "180.0");
    assert_eq!(py_float(13.7), "13.7");
    assert_eq!(py_round(13.456, 2), "13.46");
    assert_eq!(py_round(12.0, 2), "12.0");
    assert_eq!(column_width("舞萌ab"), 6);
    assert_eq!(ellipsis("abcdef", 4), "abc...");
    assert_eq!(ellipsis("abc", 4), "abc");
    assert_eq!(civil_from_days(0), (1970, 1, 1));
    assert_eq!(civil_from_days(20_781), (2026, 11, 24));
}

#[test]
fn rng_sample_is_unique() {
    let mut rng = Rng::new(42);
    let s = rng.sample(&[1, 2, 3, 4, 5, 6], 5);
    let mut sorted = s.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), 5);
}

#[test]
fn constant_maps() {
    assert_eq!(rank_map("sssp"), "SSSp");
    assert_eq!(rank_map("aa"), "AA");
    assert_eq!(badge_map("fdxp"), Some("FSDp"));
    assert_eq!(cb_sync_map("ap+"), Some(&["app"][..]));
    assert_eq!(plate_cn("晓"), "暁");
    assert_eq!(version_map("华").unwrap().1, "熊&华");
    assert_eq!(version_map("霸").unwrap().1, "舞");
    assert_eq!(version_map("鏡").unwrap(), (vec!["maimai でらっくす PRiSM"], "鏡"));
    assert!(version_map("晓").is_none());
    use maimai_mcp::core::constants::{dx_version_name, new_version_name, new_version_plate};
    assert_eq!(new_version_name(), "maimai でらっくす CiRCLE");
    assert_eq!(new_version_plate(), "丸&廻");
    assert_eq!(dx_version_name("廻"), Some("maimai でらっくす CiRCLE PLUS"));
    for name in ["丸", "廻"] {
        assert_eq!(version_map(name).unwrap(), (vec![new_version_name()], new_version_plate()));
    }
}

#[test]
fn divingfish_oauth_helpers() {
    assert_eq!(binding_label("123456789"), "QQ 12*****89");
    assert_eq!(binding_label("1234"), "QQ 1234");
    assert_eq!(extract_confirmation_code("bcdf-ghjk-lmnp").as_deref(), Some("BCDF-GHJK-LMNP"));
    assert_eq!(extract_confirmation_code("确认码： BCDFGHJKLMNP").as_deref(), Some("BCDF-GHJK-LMNP"));
    assert_eq!(extract_confirmation_code("ABCD-GHJK-LMNP"), None);
    assert_eq!(extract_confirmation_code("hello world"), None);
    // header.{"sub":"df-42"}.sig
    assert_eq!(token_subject("x.eyJzdWIiOiJkZi00MiJ9.y").as_deref(), Some("df-42"));
}

#[test]
fn lxns_code_extraction() {
    assert_eq!(extract_authorization_code("JVJ6-VPTM-MGHZ").as_deref(), Some("JVJ6-VPTM-MGHZ"));
    assert_eq!(extract_authorization_code("授权码：abcdefghijklmnop1234").as_deref(), Some("abcdefghijklmnop1234"));
    assert_eq!(
        extract_authorization_code("https://x.example/cb?code=abcdefghijklmnop1234&state=1").as_deref(),
        Some("abcdefghijklmnop1234")
    );
    assert_eq!(extract_authorization_code("hi"), None);
}

fn song(id: u32, name: &str, levels: &[(&str, f64)]) -> Song {
    Song {
        song_id: id,
        song_name: name.into(),
        artist: "SEGA".into(),
        genre: "maimai".into(),
        bpm: 150.0,
        version_str: "maimai".into(),
        version_int: 0,
        kind: "SD".into(),
        isnew: false,
        difficulties: levels
            .iter()
            .enumerate()
            .map(|(i, (lv, ds))| Difficulty {
                level_index: i as u8,
                level: lv.to_string(),
                level_value: *ds,
                note_designer: "Tester".into(),
                notes: Notes::default(),
                dx_score: 300,
                stats: None,
            })
            .collect(),
        kanji: None,
        description: None,
        is_buddy: None,
    }
}

#[test]
fn music_filters_and_level_table() {
    let songs = vec![
        song(8, "True Love Song", &[("5", 5.0), ("7", 7.0), ("10", 10.0), ("13", 13.0)]),
        song(9, "Color My World", &[("6", 6.0), ("8", 8.0), ("11+", 11.7), ("13", 13.2)]),
    ];
    let d = MaiData::new(songs, vec![], Default::default());
    assert_eq!(d.by_id(9).unwrap().song_name, "Color My World");
    let lv13 = d.level_charts("13").unwrap();
    assert_eq!(lv13[0].0, "13.2");
    assert_eq!(lv13[1].0, "13.0");
    assert_eq!(d.level_data.first().unwrap().0, "13");
    let found = d.filter(&Filter { title: Some("love"), ..Default::default() });
    assert_eq!(found.len(), 1);
    let ds = d.filter(&Filter { level_value: Some((11.0, 12.0)), matched_diffs_only: true, ..Default::default() });
    assert_eq!(ds.len(), 1);
    assert_eq!(ds[0].difficulties.len(), 1);
    assert!(d.level_charts("5").is_none(), "levels below 7.0 are excluded");
}

#[test]
fn user_json_backward_compatible() {
    let old = r#"{"qq":"123","default_source":"lxns","theme":"circle","divingfish_username":"x"}"#;
    let u: User = serde_json::from_str(old).unwrap();
    assert_eq!(u.service, Service::Lxns);
    assert_eq!(u.theme, Theme::Circle);
    let fresh: User = serde_json::from_str(r#"{"qq":"1"}"#).unwrap();
    assert_eq!(fresh.theme, Theme::PrismPlus);
}

#[test]
fn output_format_defaults_to_image_with_brief_caption() {
    use image::RgbaImage;
    use maimai_mcp::tools::{Reply, wants_full_text, wants_image};

    assert!(wants_image(None));
    assert!(wants_image(Some("image")));
    assert!(wants_image(Some("both")));
    assert!(!wants_image(Some("text")));
    assert!(!wants_image(Some(" TEXT ")));

    assert!(!wants_full_text(None));
    assert!(!wants_full_text(Some("image")));
    assert!(!wants_full_text(Some("text")));
    assert!(wants_full_text(Some("both")));
    assert!(wants_full_text(Some(" BOTH ")));

    let text_only =
        Reply::image_with_caption(RgbaImage::new(1, 1), "test", "brief", "full detail").into_result(Some("text"));
    assert_eq!(text_only.content.len(), 1);
    assert_eq!(text_only.content[0].as_text().unwrap().text, "full detail");
}

#[test]
fn alias_index_preserves_collisions_and_filter_borrows_whole_songs() {
    use maimai_mcp::core::models::Alias;
    use std::borrow::Cow;
    let aliases = vec![
        Alias { song_id: 1, song_name: "one".into(), alias: vec!["同名".into(), "同名".into()] },
        Alias { song_id: 2, song_name: "two".into(), alias: vec!["同名".into()] },
    ];
    let d = MaiData::new(vec![song(1, "One", &[("5", 5.0), ("7", 7.0)])], aliases, Default::default());
    assert_eq!(d.alias_by_alias("同名").iter().map(|a| a.song_id).collect::<Vec<_>>(), [1, 2]);
    assert_eq!(d.alias_by_id(2).len(), 1);
    let all = d.filter(&Filter::default());
    assert!(matches!(all.as_slice(), [Cow::Borrowed(_)]));
    let partial = d.filter(&Filter { level: Some(&["7"]), matched_diffs_only: true, ..Default::default() });
    assert_eq!(partial[0].difficulties.len(), 1);
    assert_eq!(d.by_id(1).unwrap().difficulties.len(), 2);
}

#[test]
fn resampling_matches_pillow_rgba_bytes() {
    use image::imageops::FilterType::{CatmullRom, Lanczos3};
    use sha2::{Digest, Sha256};
    let input = image::RgbaImage::from_fn(11, 9, |x, y| {
        image::Rgba(std::array::from_fn(|c| {
            if c == 3 {
                [0, 1, 32, 127, 191, 255][((x + y) % 6) as usize]
            } else {
                (x * 17 + y * 39 + c as u32 * 41) as u8
            }
        }))
    });
    // Independent oracle (Pillow 12.2): hashlib.sha256(PIL.Image.resize(size, filter).tobytes()).
    for (filter, (w, h), expected) in [
        (CatmullRom, (17, 4), "419881a43f668451aa2a7ee49fd24adfa7ba5c7fa3d13780d2c81811d2ac0f2d"),
        (CatmullRom, (5, 13), "a84797db0f32e51da0ee574db8ac7386be2c50d888ebc304dd65abbdc59145a5"),
        (CatmullRom, (11, 4), "9e37367e01c9f0d39c4f8624a650a21103abf7f9935ee2781a2456a79f9240e7"),
        (CatmullRom, (17, 9), "01637d84359f628e38522f5bcb15742c0b09445dc525a0b2260d62744e2a5b90"),
        (Lanczos3, (5, 13), "a72c8775396e64fa36a2e773564d19e7728598b131fd6444573b1eecebd7f1dd"),
        (Lanczos3, (11, 4), "da44dd25957f98950aa63186c9c0faf5c25082f5e60f6d3260f8733dec74946d"),
        (Lanczos3, (17, 9), "5a7c8570db222734994adcafeb00679a1457f2595b650262ceb9325f0f5fb614"),
    ] {
        let got = maimai_mcp::draw::canvas::resize_with(&input, w, h, filter);
        assert_eq!(
            Sha256::digest(got.as_raw()).iter().map(|b| format!("{b:02x}")).collect::<String>(),
            expected,
            "{filter:?} {w}x{h}"
        );
    }
    assert_eq!(maimai_mcp::draw::canvas::resize(&input, 11, 9), input);
}

#[test]
fn frosted_table_matches_rgba_reference() {
    use sha2::{Digest, Sha256};
    let input = image::RgbaImage::from_fn(137, 113, |x, y| {
        image::Rgba(std::array::from_fn(|c| (x * 17 + y * 23 + c as u32 * 41) as u8))
    });
    let img = maimai_mcp::draw::canvas::frosted_card(&input, (7, 19, 124, 103), 0.4);
    let hash = Sha256::digest(img.as_raw()).iter().map(|b| format!("{b:02x}")).collect::<String>();
    assert_eq!(hash, "2b31cf9b90060eb5c370620c39ebb0bff1dd45a92f5281e9b82f9e4df4f44382");
}
