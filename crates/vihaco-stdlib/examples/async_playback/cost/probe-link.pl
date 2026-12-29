#!/usr/bin/perl
# SPDX-FileCopyrightText: 2026 The vihaco Authors
# SPDX-License-Identifier: MIT

# Preserve rustc's dependency and platform linker arguments. Substitute the
# instrumented example object in each probe build, then link the original.
use strict;
use warnings;
my ($unit) = grep { $ARGV[$_] =~ /async_playback.*cgu\.0\.rcgu\.o$/ } 0..$#ARGV;
defined $unit or die "missing playback compilation unit among: ".join(" ",grep {/\.o$/} @ARGV);
my ($output) = grep { $ARGV[$_] eq '-o' } 0..$#ARGV;
defined $output or die "missing linker output";
my $base = $ENV{PLAYBACK_PROBE_BASE} or die "missing probe directory";
for my $kind ('count', 'time') {
    my @args = @ARGV;
    $args[$unit] = "$base.$kind.o";
    $args[$output + 1] = "$base.$kind";
    system('cc', @args) == 0 or die "link $kind: $?";
}
exec 'cc', @ARGV;
