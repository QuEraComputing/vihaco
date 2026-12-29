// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use vihaco_bytecode::Directory;

#[test]
fn raw_records() {
    // Hand-assembled, independent of the writer. One section and three PCs.
    let mut b = b"VBC3".to_vec();
    let word = |b: &mut Vec<u8>, v: u32| b.extend(v.to_le_bytes());
    word(&mut b, 1);
    word(&mut b, 2);
    b.extend(b"io");
    for n in [28, 3, 14, u32::MAX, 0, 0, 0, 0, 0, 0] {
        word(&mut b, n);
    }
    let index = b.len();
    for end in [3, 10, 14] {
        word(&mut b, end);
    }
    b.extend([0, 0, 5, 0, 0, 6, 2, 0, 0, 0, 19, 8, 1, 0]);
    for n in 0..b.len() {
        assert!(Directory::open(&b[..n]).is_err());
    }
    let mut old = b.clone();
    old[..4].copy_from_slice(b"VIM1");
    assert!(Directory::open(&old).is_err());
    let d = Directory::open(&b).unwrap();
    let s = d.select("io").unwrap();
    assert_eq!(s.name(), "io");
    assert_eq!(s.record(2).unwrap(), [19, 8, 1, 0]);
    assert_eq!(s.record(0).unwrap(), [0, 0, 5]);
    assert_eq!(s.record(1).unwrap(), [0, 0, 6, 2, 0, 0, 0]);
    assert!(s.record(3).is_err());
    assert!(s.record(usize::MAX).is_err());
    for end in [0, 2, 3, 5, 15, u32::MAX] {
        b[index + 4..index + 8].copy_from_slice(&end.to_le_bytes());
        let bad = Directory::open(&b).unwrap();
        assert!(bad.select("io").unwrap().record(1).is_err());
    }
}
