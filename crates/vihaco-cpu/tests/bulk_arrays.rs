// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use vihaco_abi::{Type, traits::Reset};
use vihaco_cpu::CPU;

#[test]
fn moved_arrays_retain_their_buffer_and_check_the_element_tag() {
    let mut cpu = CPU::default();
    let mut words = Vec::with_capacity(8);
    words.extend([30, 10, 20]);
    let buffer = words.as_ptr();
    let id = cpu.alloc_array(Type::U64, words);
    let slice = cpu.array_slice(id, &Type::U64).unwrap();
    assert_eq!(slice.as_ptr(), buffer);
    assert_eq!(slice, &[30, 10, 20]);
    assert!(cpu.array_slice(id, &Type::F64).is_err());

    let empty = cpu.alloc_array(Type::U64, vec![]);
    assert!(cpu.array_slice(empty, &Type::U64).unwrap().is_empty());
    assert!(cpu.array_slice(empty, &Type::F64).is_err());
}

#[test]
fn invalid_and_stale_references_cannot_read_or_free_a_live_array() {
    let mut cpu = CPU::default();
    let freed = cpu.alloc_array(Type::U64, vec![1]);
    cpu.dealloc(freed).unwrap();
    assert!(cpu.dealloc(freed).is_err());
    assert!(cpu.array_slice(freed, &Type::U64).is_err());

    let before_reset = cpu.alloc_array(Type::U64, vec![2]);
    assert!(cpu.array_slice(freed, &Type::U64).is_err());
    assert!(cpu.dealloc(freed).is_err());
    assert_eq!(cpu.array_slice(before_reset, &Type::U64).unwrap(), &[2]);
    cpu.reset();
    assert!(cpu.array_slice(before_reset, &Type::U64).is_err());

    let live = cpu.alloc_array(Type::U64, vec![3]);
    for invalid in [0, 1, u64::MAX, freed, before_reset] {
        assert!(cpu.array_slice(invalid, &Type::U64).is_err());
        assert!(cpu.dealloc(invalid).is_err());
    }
    assert_eq!(cpu.array_slice(live, &Type::U64).unwrap(), &[3]);
}
