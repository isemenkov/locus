#!/bin/sh
# Stands in for xwayland-satellite in tests/xwayland.rs.
#
# Usage: fake-satellite.sh OUT MODE [satellite arguments]
#
# MODE: `stay` accepts one X client and keeps running, `exit` accepts one
# and exits 0, `fail` exits 1 without accepting, `old` fails the
# `--test-listenfd-support` check. Each start appends one line to OUT/log:
#   DISPLAY=<value or unset>|<argv, space separated>|<fd targets>|<accepted>
out=$1
mode=$2
shift 2
if [ "$1" = --test-listenfd-support ]; then
    [ "$mode" = old ] && exit 1
    exit 0
fi
argv="$*"
fds=
targets=
shift
while [ "$1" = -listenfd ]; do
    fds="$fds $2"
    targets="$targets $(readlink "/proc/$$/fd/$2")"
    shift 2
done
accepted=0
if [ "$mode" != fail ]; then
    # shellcheck disable=SC2086
    perl -MIO::Select -e '
        my @listeners;
        for my $fd (@ARGV) {
            open(my $h, "+<&=", $fd) or exit 1;
            push @listeners, $h;
        }
        my ($ready) = IO::Select->new(@listeners)->can_read(5) or exit 1;
        accept(my $client, $ready) or exit 1;
        exit 0;
    ' $fds && accepted=1
fi
printf 'DISPLAY=%s|%s|%s|%s\n' "${DISPLAY-unset}" "$argv" "${targets# }" "$accepted" >> "$out/log"
case $mode in
    stay) exec sleep 30 ;;
    fail) exit 1 ;;
    *) exit 0 ;;
esac
