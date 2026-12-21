#!/bin/sh
set -eu
dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
exec sh "$dir/run_benchmark.sh" waitbench "${1:-linux}" "${2:-2000}" "2000"
