#!/usr/bin/perl
# SPDX-FileCopyrightText: 2026 The vihaco Authors
# SPDX-License-Identifier: MIT

# Instrument the emitted Apple Silicon function containing instruction dispatch.
# The step_with poll contains the exhaustive match and its route polls. Keep
# the outer stream loop, scheduler and separately compiled callees outside the count.
use strict;
use warnings;

my ($mode, $input) = @ARGV;
open my $file, '<', $input or die "$input: $!";
local $/;
my $assembly = <$file>;
my ($symbol, $body) = $assembly =~ /^( __RNCINv\w*?18instruction_stream\w*?9step_with\w* ):\n(.*?^\s*\.cfi_endproc)/msx
    or die "missing checked step dispatch poll symbol";
my $counter = 'Lplayback_metric';
my @lines = split /\n/, $body;
my $native = grep /^\s+[a-z][a-z.0-9]*(?:\s|$)/, @lines;
die "unexpectedly small dispatch poll" if $native < 100;
if ($mode eq 'symbol') {
    print "$symbol\n";
    exit;
}

if ($mode eq 'count') {
    my (@result, @block);
    # Preserve scratch registers and flags across probes, including when the
    # original function uses the AArch64 red zone below its stack pointer.
    my $flush = sub {
        return unless @block;
        my $count = scalar @block;
        push @result, "\tstp x16, x17, [sp, #-144]!", "\tadrp x16, $counter\@PAGE",
            "\tldr x17, [x16, $counter\@PAGEOFF]", "\tadd x17, x17, #$count",
            "\tstr x17, [x16, $counter\@PAGEOFF]", "\tldp x16, x17, [sp], #144", @block;
        @block = ();
    };
    for my $line (@lines) {
        if ($line =~ /^\s+([a-z][a-z.0-9]*)\b/) {
            my $op = $1;
            push @block, $line;
            $flush->() if $op =~ /^(b(\..*)?|br|bl|blr|ret|brk|cbz|cbnz|tbz|tbnz)$/;
        } else {
            $flush->();
            push @result, $line;
        }
    }
    $flush->();
    my $counted = join "\n", @result;
    # Test-bit branch displacement is 14 bits. Probe insertion can put its
    # original destination out of range. Count the original branch once.
    $counted =~ s/^\s*(tbz|tbnz)\s+(.+), (LBB\d+_\d+)$/"\t".($1 eq 'tbz' ? 'tbnz' : 'tbz')." $2, 8f\n\tb $3\n8:"/gme;
    $assembly =~ s/\Q$body\E/$counted/;
} elsif ($mode eq 'time') {
    # The counter frequency is read from CNTFRQ_EL0 by the wrapper. Each
    # elapsed interval includes callees and excludes time between polls.
    $assembly =~ s/^\Q$symbol\E:$/.globl _playback_poll_body\n_playback_poll_body:/m;
    $assembly .= <<"ASM";
    .section __TEXT,__text,regular,pure_instructions
    .p2align 2
$symbol:
    stp x19, x30, [sp, #-16]!
    isb
    mrs x19, cntvct_el0
    isb
    bl _playback_poll_body
    isb
    mrs x8, cntvct_el0
    sub x8, x8, x19
    adrp x9, $counter\@PAGE
    ldr x10, [x9, $counter\@PAGEOFF]
    add x10, x10, x8
    str x10, [x9, $counter\@PAGEOFF]
    ldp x19, x30, [sp], #16
    ret
ASM
} else { die "unknown probe $mode"; }

# Write two native u64s to stderr on normal exit: counter and timer frequency.
$assembly =~ s/^_main:$/.globl _playback_main_body\n_playback_main_body:/m or die "missing main";
$assembly .= <<"ASM";
    .section __DATA,__data
    .p2align 3
$counter:
    .quad 0, 0
    .section __TEXT,__text,regular,pure_instructions
    .p2align 2
_main:
    stp x19, x30, [sp, #-16]!
    bl _playback_main_body
    mov x19, x0
    mov x0, #2
    adrp x1, $counter\@PAGE
    add x1, x1, $counter\@PAGEOFF
    mrs x3, cntfrq_el0
    str x3, [x1, #8]
    mov x2, #16
    bl _write
    mov x0, x19
    ldp x19, x30, [sp], #16
    ret
ASM
print $assembly;
