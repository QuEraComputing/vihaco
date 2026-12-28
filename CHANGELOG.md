# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

<!--
This is the ONE changelog for the whole workspace. Every crate shares a single
version and ships under a single `v0.x.y` tag, so per-crate changelogs would
each hold a fragment of the same story; the entries below are the union of the
twelve files this replaces.

release-plz maintains it via the `vihaco` package's `changelog_path` +
`changelog_include` (see release-plz.toml). It inserts new releases directly
below the `## [Unreleased]` heading, so do not remove or reword that line.
-->

## [Unreleased]

## [0.10.0](https://github.com/QuEraComputing/vihaco/compare/v0.9.1...v0.10.0) - 2026-12-28

### Added

- [**breaking**] introduce SST v3 and check CPU heap objects by type ID ([#242](https://github.com/QuEraComputing/vihaco/pull/242))

### Other

- [**breaking**] remove file-wide contexts from SST ([#244](https://github.com/QuEraComputing/vihaco/pull/244))
- [**breaking**] retire legacy types and encode section-local type references ([#243](https://github.com/QuEraComputing/vihaco/pull/243))
- [**breaking**] unify module type declarations and references ([#240](https://github.com/QuEraComputing/vihaco/pull/240))
- [**breaking**] separate scalar literals from module constants ([#239](https://github.com/QuEraComputing/vihaco/pull/239))
- [**breaking**] remove Value and Ty generics from LocalModule and use concrete ABI types throughout ([#238](https://github.com/QuEraComputing/vihaco/pull/238))

## [0.9.1](https://github.com/QuEraComputing/vihaco/compare/v0.9.0...v0.9.1) - 2026-12-18

### Added

- expose bulk array allocation, checked reads and deallocation on CPU ([#249](https://github.com/QuEraComputing/vihaco/pull/249))

## [0.9.0](https://github.com/QuEraComputing/vihaco/compare/v0.8.1...v0.9.0) - 2026-12-07

### Added

- *(runtime)* [**breaking**] add annotated step route authoring foundations ([#219](https://github.com/QuEraComputing/vihaco/pull/219))
- *(runtime)* match composite instructions by route ([#222](https://github.com/QuEraComputing/vihaco/pull/222))
- *(runtime)* construct composite instructions by route ([#221](https://github.com/QuEraComputing/vihaco/pull/221))
- SST disassembler and per-section machines for heterogeneous files ([#196](https://github.com/QuEraComputing/vihaco/pull/196))
- [**breaking**] SST tooling: Print derive, checker, formatter, assembler-style syntax ([#192](https://github.com/QuEraComputing/vihaco/pull/192))
- [**breaking**] flat SST sections and a flat `.text` stream with `@name:` symbols ([#177](https://github.com/QuEraComputing/vihaco/pull/177))
- [**breaking**] rebase typed heap from #183 onto main ([#229](https://github.com/QuEraComputing/vihaco/pull/229))
- add compiler module builder and SST emitter ([#228](https://github.com/QuEraComputing/vihaco/pull/228))
- *(runtime)* [**breaking**] resolve field routes to declaration markers ([#224](https://github.com/QuEraComputing/vihaco/pull/224))
- *(stdlib)* expose borrowed Loadable parts ([#210](https://github.com/QuEraComputing/vihaco/pull/210))

### Fixed

- *(runtime)* [**breaking**] respect composite device field visibility ([#218](https://github.com/QuEraComputing/vihaco/pull/218)) ([#230](https://github.com/QuEraComputing/vihaco/pull/230))

### Other

- Remove legacy non-`typed-declarations` and `program-image-execution`; remove `#[cfg]` flags ([#217](https://github.com/QuEraComputing/vihaco/pull/217))
- Add typed route declarations and topology inspection ([#225](https://github.com/QuEraComputing/vihaco/pull/225))

## [0.8.1](https://github.com/QuEraComputing/vihaco/compare/v0.8.0...v0.8.1) - 2026-11-18

### Added

- *(runtime)* generate inspection for composite instructions ([#202](https://github.com/QuEraComputing/vihaco/pull/202))

## [0.8.0](https://github.com/QuEraComputing/vihaco/compare/v0.7.0...v0.8.0) - 2026-11-17

### Added

- [**breaking**] make message recipe delegation explicit ([#199](https://github.com/QuEraComputing/vihaco/pull/199))
- *(stdlib)* add debugger breakpoints and single-step execution ([#198](https://github.com/QuEraComputing/vihaco/pull/198))

## [0.7.0](https://github.com/QuEraComputing/vihaco/compare/v0.6.0...v0.7.0) - 2026-10-27

### Added

- [**breaking**] add ability to mark program metadata in SST file ([#159](https://github.com/QuEraComputing/vihaco/pull/159))

### Other

- Add `Loadable` wrapper for program images and machines ([#162](https://github.com/QuEraComputing/vihaco/pull/162))
- Separate program ownership from execution state ([#160](https://github.com/QuEraComputing/vihaco/pull/160))
- Updated docs for `program-image-execution` feature flag ([#163](https://github.com/QuEraComputing/vihaco/pull/163))

## [0.6.0](https://github.com/QuEraComputing/vihaco/compare/v0.5.0...v0.6.0) - 2026-10-16

### Added

- add typed CPU execution and direct runtime parsing ([#137](https://github.com/QuEraComputing/vihaco/pull/137))
- generate flat composite instruction sets with compile-time Step coverage ([#135](https://github.com/QuEraComputing/vihaco/pull/135))

### Other

- Add `BuildMessage` and `MemberOf` trait ([#147](https://github.com/QuEraComputing/vihaco/pull/147))
- Add instruction phases and loader capability-based lowering ([#138](https://github.com/QuEraComputing/vihaco/pull/138))
- Add typed declarations and `Execute`, `Step`, and `Dispatch` execution traits ([#131](https://github.com/QuEraComputing/vihaco/pull/131))
- Update `Step` and `Dispatch` to return `eyre::Result<()>` ([#140](https://github.com/QuEraComputing/vihaco/pull/140))
- Update CPU internals visibility ([#127](https://github.com/QuEraComputing/vihaco/pull/127))
- Add append-only heap ability ([#124](https://github.com/QuEraComputing/vihaco/pull/124))

## [0.5.0](https://github.com/QuEraComputing/vihaco/compare/v0.4.0...v0.5.0) - 2026-09-23

### Other

- Changed CPU to use `u64` as its value ([#85](https://github.com/QuEraComputing/vihaco/pull/85))
- Update CPU frame model ([#110](https://github.com/QuEraComputing/vihaco/pull/110))
- Change `stack.pop()` error check in `op_conditional_branch` to be lazy ([#83](https://github.com/QuEraComputing/vihaco/pull/83))
- Changed `expect_exactly_one_effect` to perform a match on variants instead of building iterators ([#88](https://github.com/QuEraComputing/vihaco/pull/88))

## [0.4.0](https://github.com/QuEraComputing/vihaco/compare/v0.3.1...v0.4.0) - 2026-08-20

### Other

- Add dialect name to instruction parser ([#75](https://github.com/QuEraComputing/vihaco/pull/75))
- Allow nested composites with `#[composite]` macro ([#78](https://github.com/QuEraComputing/vihaco/pull/78))
- Added validation for unique instruction names in pattern parser; added tests ([#74](https://github.com/QuEraComputing/vihaco/pull/74))

## [0.3.1](https://github.com/QuEraComputing/vihaco/compare/v0.3.0...v0.3.1) - 2026-08-19

### Other

- *(release)* one `v0.x.y` tag and GitHub Release per release ([#71](https://github.com/QuEraComputing/vihaco/pull/71))
- Make `#[syntax_class(..)]` `head` argument optional ([#66](https://github.com/QuEraComputing/vihaco/pull/66))

## [0.3.0](https://github.com/QuEraComputing/vihaco/compare/vihaco-v0.2.0...vihaco-v0.3.0) - 2026-08-18

### Other

- Added parsing for list of `name: type` parameters in function ([#65](https://github.com/QuEraComputing/vihaco/pull/65))
- Added `GlobalClock` component to stdlib crate ([#63](https://github.com/QuEraComputing/vihaco/pull/63))
- Allow new `metadata` class for pattern parser ([#59](https://github.com/QuEraComputing/vihaco/pull/59))
- Added `component!` macro ([#57](https://github.com/QuEraComputing/vihaco/pull/57))
- [**breaking**] split vihaco monolith into focused crates (+ per-trait derive crates) ([#50](https://github.com/QuEraComputing/vihaco/pull/50))
- Updated and fixed syntax/parser implementation for missing derives, missing generic type parsing, and automatic `SurfaceInstruction` impl ([#48](https://github.com/QuEraComputing/vihaco/pull/48))

<!--
#65 and #63 are documented here after the fact. The 0.3.0 release PR generated
its changelogs at `6a8e24c`, but the release job did not run until four days
later, tagging and publishing from `2d60335` — so both PRs are inside the
published 0.3.0 crates while appearing in none of the per-crate changelogs.
-->

## [0.2.0](https://github.com/QuEraComputing/vihaco/compare/vihaco-v0.1.1...vihaco-v0.2.0) - 2026-07-29

### Other

- Parser refactor to support values, types, instructions ([#40](https://github.com/QuEraComputing/vihaco/pull/40))
- Refactor multi-section implementation ([#37](https://github.com/QuEraComputing/vihaco/pull/37))
- Multi-section bytecode support ([#31](https://github.com/QuEraComputing/vihaco/pull/31))

## [0.1.1](https://github.com/QuEraComputing/vihaco/releases/tag/vihaco-v0.1.1) - 2026-06-22

### Other

- rename vihaco-macros crate to vihaco-derive ([#21](https://github.com/QuEraComputing/vihaco/pull/21))
- open-source setup — MIT legal files, SPDX headers, license CI + mise/prek ([#19](https://github.com/QuEraComputing/vihaco/pull/19))
- Cleanup derive_machine.rs ([#14](https://github.com/QuEraComputing/vihaco/pull/14))
- Add HeapDealloc ([#11](https://github.com/QuEraComputing/vihaco/pull/11))
- Fix function returns in vihaco-cpu ([#3](https://github.com/QuEraComputing/vihaco/pull/3))
- Prep crates: workspace metadata + internal dep restructure ([#2](https://github.com/QuEraComputing/vihaco/pull/2))
- Import vihaco crates and set up workspace + CI
