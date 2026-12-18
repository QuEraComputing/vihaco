// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

#[path = "heap.rs"]
mod heap;

use crate::Word;
use heap::Heap;
use vihaco_abi::Type;

#[vihaco_runtime::component]
#[instructions { crate::cpu }]
#[derive(Default, Debug)]
pub struct CPU {
    pub(crate) heap: Heap,
}

impl CPU {
    /// Move encoded words into a full array and return its reference on this CPU.
    ///
    /// The array keeps the vector's buffer and order. Spare capacity does not
    /// allow additional pushes. The caller supplies the element type and is
    /// responsible for encoding each word accordingly.
    ///
    /// ```
    /// use vihaco_abi::Type;
    /// use vihaco_cpu::CPU;
    ///
    /// let mut cpu = CPU::default();
    /// let id = cpu.alloc_array(Type::U64, vec![30, 10, 20]);
    /// let words = cpu.array_slice(id, &Type::U64)?;
    /// assert_eq!(words, &[30, 10, 20]);
    /// cpu.dealloc(id)?;
    /// # Ok::<(), eyre::Report>(())
    /// ```
    pub fn alloc_array(&mut self, elem: Type, values: Vec<Word>) -> u64 {
        self.heap.alloc_array(elem, values)
    }

    /// Borrow the initialized words of an array in index order.
    ///
    /// Finish using the slice before mutating the CPU.
    ///
    /// # Errors
    ///
    /// Returns an error if the reference is invalid on this CPU, names a
    /// struct, or has a different element type, even for an empty array.
    pub fn array_slice(&self, reference: u64, elem: &Type) -> eyre::Result<&[Word]> {
        self.heap.array_slice(reference, elem)
    }

    /// Free an array or struct on this CPU, invalidating all copies of its
    /// reference. Resetting the CPU also frees all live objects.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid or already freed reference.
    pub fn dealloc(&mut self, reference: u64) -> eyre::Result<()> {
        self.heap.dealloc(reference)
    }
}

impl vihaco_abi::traits::Reset for CPU {
    fn reset(&mut self) {
        self.heap.clear();
    }
}
