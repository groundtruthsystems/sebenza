#!/bin/sh
# Test-only `claude` from before one folder could confine it. It must never
# be asked to run a turn.
[ "$1" = "--version" ] && echo "2.1.357 (Claude Code)" && exit 0
exit 9
