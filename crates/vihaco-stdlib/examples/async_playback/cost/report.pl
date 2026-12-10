#!/usr/bin/perl
# SPDX-FileCopyrightText: 2026 The vihaco Authors
# SPDX-License-Identifier: MIT

use strict;
use warnings;
use List::Util qw(sum);
my ($out) = @ARGV;
sub contents {
    open my $file, '<:raw', $_[0] or die "$_[0]: $!";
    local $/;
    return scalar <$file>;
}
sub metric {
    my $data = contents($_[0]);
    die "invalid probe report $_[0]" unless length($data) == 16;
    my ($value, $frequency) = unpack('Q<Q<', $data);
    die "inactive probe $_[0]" unless $value && $frequency;
    return ($value, $frequency);
}
my (%bytes, %instructions);
for my $v ('generated', 'handwritten') {
    (undef, $bytes{$v}) = split /\s+/, contents("$out/$v.code");
    ($instructions{$v}) = metric("$out/$v.count.bin");
    print "$v checked step poll: $bytes{$v} native bytes, $instructions{$v} instructions per replay\n";
}

# Alternate the order inside each pair to distribute drift across variants.
# Sample each in a fresh process after a separate warm-up of both binaries.
my $replays = 20000;
my (@ratios, %samples);
sub sample {
    my ($variant, $n) = @_;
    local $ENV{PLAYBACK_COST_REPLAYS} = $n;
    my $report = "$out/$variant.time.bin";
    { local *STDERR;
      open STDERR, '>:raw', $report or die $!;
      # Assign the child's fd 2 explicitly; localized Perl handles need not be fd 2.
      my $pid = fork() // die $!;
      if (!$pid) {
          use POSIX ();
          POSIX::dup2(fileno(STDERR), 2);
          exec "$out/$variant.time";
          die $!;
      }
      waitpid($pid, 0);
      die "timing $variant failed: $?" if $?;
    }
    my ($ticks, $freq) = metric($report);
    return 1e9 * $ticks / ($freq * $n);
}
sample($_, 1000) for ('generated', 'handwritten');
open my $table, '>', "$out/timing.tsv" or die $!;
for my $pair (0..23) {
    for my $v ($pair % 2 ? qw(handwritten generated) : qw(generated handwritten)) {
        push @{$samples{$v}}, sample($v, $replays);
    }
    my ($g,$h) = map { $samples{$_}[-1] } qw(generated handwritten);
    push @ratios, log($g/$h);
    print $table "$pair\t$g\t$h\n";
}
close $table;
srand(4521);
my @bootstrap = sort {$a <=> $b} map {
    exp(sum(map { $ratios[int(rand @ratios)] } @ratios) / @ratios)
} 1..5000;
for my $v (qw(generated handwritten)) {
    my @sorted = sort {$a <=> $b} @{$samples{$v}};
    printf "%s median %.2f ns in checked step poll per replay\n", $v, ($sorted[11]+$sorted[12])/2;
}
printf "paired geometric mean ratio %.4f, bootstrap 95%% interval [%.4f, %.4f]\n",
    exp(sum(@ratios)/@ratios), $bootstrap[125], $bootstrap[4874];
die "generated checked step poll exceeds handwritten native size" if $bytes{generated} > $bytes{handwritten};
die "generated checked step poll executes more instructions" if $instructions{generated} > $instructions{handwritten};
