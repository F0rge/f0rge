//! JPEGs made on the spot, and what a test reads back from one.

use std::{fs, path::Path};

use sha2::{Digest, Sha256};

use crate::support::TestApp;

/// How many codes of each length (1 to 16 bits) the standard DC table has, for the sizes 0 to 11.
const DC_LENGTHS: [u8; 16] = [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0];

/// A readable JPEG of one grey. Python's `_jpeg(red)` and `jpeg(w, h, colour)`: another shade
/// is another file, and so is its small copy.
///
/// Every 8x8 block of one grey is a single number, so this is a whole encoder.
pub fn jpeg(width: u16, height: u16, shade: u8) -> Vec<u8> {
    let mut file = vec![0xFF, 0xD8];
    let mut segment = |marker: u8, body: &[u8]| {
        file.extend([0xFF, marker]);
        file.extend((body.len() as u16 + 2).to_be_bytes());
        file.extend(body);
    };
    segment(0xE0, b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0");
    segment(0xDB, &[&[0][..], &[8; 64]].concat());
    let [h1, h2] = height.to_be_bytes();
    let [w1, w2] = width.to_be_bytes();
    let channels = [1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0];
    segment(0xC0, &[&[8, h1, h2, w1, w2, 3][..], &channels].concat());
    let sizes: Vec<u8> = (0..12).collect();
    segment(0xC4, &[&[0x00][..], &DC_LENGTHS, &sizes].concat());
    // One code in the second table, the bit 0: "the rest of the block is empty".
    segment(0xC4, &[&[0x10, 1][..], &[0; 15], &[0x00]].concat());
    segment(0xDA, &[3, 1, 0, 2, 0, 3, 0, 0, 63, 0]);

    let blocks = usize::from(width.div_ceil(8)) * usize::from(height.div_ceil(8));
    let mut bits = first_luminance(i32::from(shade) - 128);
    // No change from the block before ("00") and the end ("0"): twice for the colours of the
    // first block, three times for every other one.
    bits.push_str(&"000".repeat(2 + 3 * (blocks - 1)));
    while !bits.len().is_multiple_of(8) {
        bits.push('1');
    }
    for byte in bits.as_bytes().chunks(8) {
        let byte = u8::from_str_radix(std::str::from_utf8(byte).unwrap(), 2).unwrap();
        file.push(byte);
        if byte == 0xFF {
            file.push(0);
        }
    }
    file.extend([0xFF, 0xD9]);
    file
}

/// The bits of the first luminance block: the size's code, the value, the end of the block.
fn first_luminance(value: i32) -> String {
    let size = 32 - value.unsigned_abs().leading_zeros();
    let code = [
        "00", "010", "011", "100", "101", "110", "1110", "11110", "111110",
    ][size as usize];
    if size == 0 {
        return format!("{code}0");
    }
    let digits = if value < 0 {
        value + (1 << size) - 1
    } else {
        value
    };
    format!("{code}{digits:0width$b}0", width = size as usize)
}

/// Width and height of a JPEG, from its frame header.
#[track_caller]
pub fn dimensions(jpeg: &[u8]) -> (u16, u16) {
    assert!(jpeg.starts_with(&[0xFF, 0xD8]), "not a JPEG");
    let mut at = 2;
    loop {
        let number = |from: usize| u16::from_be_bytes([jpeg[from], jpeg[from + 1]]);
        match jpeg[at + 1] {
            0xC0..=0xC3 => return (number(at + 7), number(at + 5)),
            _ => at += 2 + usize::from(number(at + 2)),
        }
    }
}

pub fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// How many stored JPEGs are in folders of this name, Python's `rglob("<folder>/*.jpg")`.
pub fn stored_jpegs(app: &TestApp, folder: &str) -> usize {
    fn count(at: &Path, folder: &str) -> usize {
        let Ok(entries) = fs::read_dir(at) else {
            return 0;
        };
        let here = at.file_name().is_some_and(|name| name == folder);
        entries
            .map(|entry| entry.unwrap().path())
            .map(|path| match path.is_dir() {
                true => count(&path, folder),
                false => usize::from(here && path.extension().is_some_and(|kind| kind == "jpg")),
            })
            .sum()
    }
    count(app.fakes().storage.folder(), folder)
}
