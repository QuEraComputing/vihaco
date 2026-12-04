# SPDX-FileCopyrightText: 2026 The vihaco Authors
# SPDX-License-Identifier: MIT

from __future__ import annotations

from collections.abc import Callable, Generator, Sequence
from contextlib import contextmanager
from typing import Literal, Protocol, TypeVar, cast


# These protocols describe the subset of the native fixtures exercised here.
class Instruction(Protocol):
    @property
    def device_path(self) -> Sequence[str]: ...
    @property
    def dialect(self) -> str: ...
    @property
    def mnemonic(self) -> str: ...


class InstructionInfo(Instruction, Protocol):
    @property
    def operand_types(self) -> list[str]: ...


class Label(Protocol):
    @property
    def name(self) -> str: ...


class ProgramDialect(Protocol):
    def const_u64(self, value: int, /) -> Instruction: ...
    def const_i32(self, value: int, /) -> Instruction: ...
    def const_f32(self, value: float, /) -> Instruction: ...
    def const_string(self, value: str | int, /) -> Instruction: ...
    def br(self, target: Label | int, /) -> Instruction: ...


class ApplicationDialect(Protocol):
    def instruction(self, mnemonic: Literal["instruction"], /) -> Callable[[], Instruction]: ...
    def accept(self, value: int, /) -> Instruction: ...


DialectT = TypeVar("DialectT", covariant=True)


class Device(Protocol[DialectT]):
    def dialect(self, name: str, /) -> DialectT: ...


class Machine(Protocol[DialectT]):
    def instructions(self) -> Sequence[InstructionInfo]: ...
    def device(self, *path: str) -> Device[DialectT]: ...


class Bindings(Protocol[DialectT]):
    @property
    def machine(self) -> Machine[DialectT]: ...
    def Label(self, name: str, /) -> Label: ...


class RuntimeConstructor(Protocol):
    def __call__(self, *args: object) -> Instruction: ...


@contextmanager
def raises(expected: type[Exception]) -> Generator[None, None, None]:
    try:
        yield
    except expected:
        return
    raise AssertionError(f"expected {expected.__name__}")


def construct_standard_instructions(
    bindings: Bindings[ProgramDialect],
) -> dict[str, Instruction]:
    machine = bindings.machine
    constants: list[tuple[tuple[str, ...], list[str]]] = [
        (tuple(row.device_path), row.operand_types)
        for row in machine.instructions()
        if row.dialect == "program" and row.mnemonic == "const_u64"
    ]
    assert constants == [
        (("execution",), ["u64"]),
        (("other",), ["u64"]),
    ]

    left = machine.device("execution").dialect("program")
    right = machine.device("other").dialect("program")
    const = left.const_u64(42)
    branch = right.br(bindings.Label("done"))
    literal = left.const_i32(-42)
    string = right.const_string("line\nvalue")
    assert const.device_path == ["execution"]
    assert branch.device_path == ["other"]
    assert branch.dialect == "program"
    assert branch.mnemonic == "br"

    # Exercise PyO3's runtime argument checks with intentionally invalid calls.
    runtime_const_u64 = cast(RuntimeConstructor, left.const_u64)
    invalid_calls: list[tuple[tuple[object, ...], type[Exception]]] = [
        ((), TypeError),
        ((1, 2), TypeError),
        (("42",), TypeError),
        ((-1,), OverflowError),
        ((2**64,), OverflowError),
    ]
    for args, expected in invalid_calls:
        with raises(expected):
            runtime_const_u64(*args)

    with raises(OverflowError):
        left.const_f32(1e300)
    assert not hasattr(left, "unknown")
    with raises(KeyError):
        machine.device("secondary")

    return {"const": const, "branch": branch, "literal": literal, "string": string}


def construct_custom_instruction(bindings: Bindings[ApplicationDialect]) -> Instruction:
    dialect = bindings.machine.device("device").dialect("application")
    assert dialect.instruction("instruction")().mnemonic == "instruction"
    return dialect.accept(7)
