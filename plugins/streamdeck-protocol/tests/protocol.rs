//! The protocol against Elgato's documentation and against what a Stream Deck XL (2022), firmware 2.01.002,
//! showed on 2026-11-30. The reports here are built in the shape that device sent; they are not captures, and
//! the serial number is made up.

use jukelet_plugin_streamdeck_protocol::{
    Change, Error, FEATURE_LENGTH, INPUT_LENGTH, Keys, Model, OUTPUT_LENGTH, SERIAL_REPORT,
    brightness, serial, show_logo,
};

/// An image of a model's key size whose pixels differ, so that its JPEG file needs several reports.
fn noise(model: Model) -> Vec<u8> {
    let pixels = usize::from(model.image_size()) * usize::from(model.image_size());
    let mut state = 1u32;
    (0..pixels * 3)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 24) as u8
        })
        .collect()
}

/// The input report of an XL with these keys down, in the shape the device sent: 512 bytes that start with
/// 01 00 20 00, a byte per key, and zeroes after them.
fn report(down: &[usize]) -> Vec<u8> {
    let mut report = vec![0; INPUT_LENGTH];
    report[..4].copy_from_slice(&[0x01, 0x00, 0x20, 0x00]);
    for key in down {
        report[4 + key] = 1;
    }
    report
}

#[test]
fn the_families_are_told_apart_by_product() {
    for product in [0x006d, 0x0080, 0x00a5, 0x00b9] {
        assert_eq!(Model::from_product(product), Some(Model::Classic));
    }
    for product in [0x006c, 0x008f, 0x00ba] {
        assert_eq!(Model::from_product(product), Some(Model::Xl));
    }
    // The Mini and the first Stream Deck speak older protocols.
    for product in [0x0063, 0x0090, 0x0060] {
        assert_eq!(Model::from_product(product), None);
    }
    assert_eq!(
        (Model::Classic.rows(), Model::Classic.columns()),
        (3, 5),
        "fifteen keys"
    );
    assert_eq!((Model::Xl.keys(), Model::Xl.image_size()), (32, 96));
    assert_eq!(Model::Classic.image_size(), 72);
}

#[test]
fn an_image_is_sent_in_reports_of_full_length_with_a_header_each() {
    for model in [Model::Classic, Model::Xl] {
        let reports = model.key_image(7, &noise(model)).unwrap();
        assert!(reports.len() > 1, "noise does not fit in one report");

        let mut file = Vec::new();
        for (number, report) in reports.iter().enumerate() {
            assert_eq!(report.len(), OUTPUT_LENGTH);
            assert_eq!(report[..3], [0x02, 0x07, 7]);
            assert_eq!(report[3], u8::from(number == reports.len() - 1), "last");
            let length = usize::from(u16::from_le_bytes([report[4], report[5]]));
            assert_eq!(
                usize::from(u16::from_le_bytes([report[6], report[7]])),
                number
            );
            if number < reports.len() - 1 {
                assert_eq!(length, OUTPUT_LENGTH - 8, "all but the last are full");
            }
            assert!(
                report[8 + length..].iter().all(|byte| *byte == 0),
                "the rest is zeroes"
            );
            file.extend_from_slice(&report[8..8 + length]);
        }
        assert_eq!(file[..2], [0xff, 0xd8], "a JPEG file starts");
        assert_eq!(file[file.len() - 2..], [0xff, 0xd9], "and ends");
    }
}

#[test]
fn a_ready_jpeg_file_is_cut_into_the_same_reports() {
    let file: Vec<u8> = (0..2500u32).map(|byte| byte as u8).collect();
    let reports = Model::Classic.image_reports(14, &file).unwrap();
    assert_eq!(reports.len(), 3);
    assert_eq!(reports[2][..8], [0x02, 0x07, 14, 1, 0xd4, 0x01, 2, 0]);
    assert_eq!(reports[2][8..8 + 468], file[2032..]);
    assert_eq!(
        Model::Classic.image_reports(15, &file),
        Err(Error::NoSuchKey)
    );
    assert_eq!(Model::Classic.image_reports(0, &[]), Err(Error::Encoding));
}

#[test]
fn a_dark_key_takes_one_report() {
    let black = vec![0; 96 * 96 * 3];
    assert_eq!(Model::Xl.key_image(0, &black).unwrap().len(), 1);
}

#[test]
fn an_image_for_no_key_or_of_another_size_is_refused() {
    let image = noise(Model::Xl);
    assert_eq!(Model::Xl.key_image(32, &image), Err(Error::NoSuchKey));
    assert_eq!(Model::Classic.key_image(0, &image), Err(Error::WrongSize));
    assert_eq!(Model::Xl.key_image(0, &image[1..]), Err(Error::WrongSize));
}

#[test]
fn keys_count_from_the_top_left_along_the_rows() {
    // Observed: the four corners of an XL pressed in turn gave the keys 0, 7, 24 and 31.
    let mut keys = Keys::new(Model::Xl);
    let mut seen = Vec::new();
    for corner in [0, 7, 24, 31] {
        for down in [vec![corner], vec![]] {
            seen.extend(keys.update(&report(&down)));
        }
    }
    let expected: Vec<Change> = [0, 7, 24, 31]
        .into_iter()
        .flat_map(|key| [true, false].map(|down| Change { key, down }))
        .collect();
    assert_eq!(seen, expected);
}

#[test]
fn several_keys_can_be_down_and_a_repeated_report_changes_nothing() {
    let mut keys = Keys::new(Model::Xl);
    let both = report(&[3, 9]);
    assert_eq!(
        keys.update(&both),
        [Change { key: 3, down: true }, Change { key: 9, down: true }]
    );
    assert_eq!(keys.update(&both), []);
    // A report about something else, or one cut short, changes nothing: no key comes up.
    assert_eq!(keys.update(&both[..20]), []);
    assert_eq!(keys.update(&[0x01, 0x03, 0x20, 0x00, 0, 0]), []);
    // Unplugged with fingers on it.
    assert_eq!(
        keys.release(),
        [
            Change {
                key: 3,
                down: false
            },
            Change {
                key: 9,
                down: false
            }
        ]
    );
    assert_eq!(keys.release(), []);
}

#[test]
fn reports_that_are_not_about_this_models_keys_are_not_read() {
    let xl = report(&[0]);
    assert_eq!(Model::Classic.key_states(&xl), None, "32 keys, not fifteen");
    assert_eq!(Model::Xl.key_states(&xl[..20]), None, "cut short");
    assert_eq!(Model::Xl.key_states(&[]), None);
    let mut other = xl.clone();
    other[1] = 0x03;
    assert_eq!(Model::Xl.key_states(&other), None, "another command");
}

#[test]
fn the_serial_number_is_read_from_its_report() {
    let mut recorded = [0u8; FEATURE_LENGTH];
    recorded[0] = SERIAL_REPORT;
    recorded[1] = 0x0e;
    // Fourteen characters, as on the XL; 32 bytes with zeroes after them.
    recorded[2..16].copy_from_slice(b"A00XX00000TEST");
    assert_eq!(serial(&recorded).as_deref(), Some("A00XX00000TEST"));

    // The documentation also allows twelve characters.
    recorded[1] = 0x0c;
    assert_eq!(serial(&recorded).as_deref(), Some("A00XX00000TE"));

    assert_eq!(serial(&[0x05, 0x0c, b'A']), None, "another report");
    assert_eq!(serial(&[SERIAL_REPORT, 0x0e, 0, 0]), None, "empty");
    assert_eq!(serial(&[SERIAL_REPORT]), None);
}

#[test]
fn feature_reports_have_the_documented_bytes() {
    let report = brightness(60);
    assert_eq!(report.len(), FEATURE_LENGTH);
    assert_eq!(report[..4], [0x03, 0x08, 60, 0]);
    assert_eq!(brightness(250)[2], 100, "no more than all of it");
    assert_eq!(show_logo()[..3], [0x03, 0x02, 0]);
}
