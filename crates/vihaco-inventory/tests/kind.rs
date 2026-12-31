// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

#[test]
fn generators_require_their_declared_inventory_kind() {
    trybuild::TestCases::new().compile_fail("tests/compile_fail/*.rs");
}
