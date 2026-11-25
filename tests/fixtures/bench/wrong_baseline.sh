#!/bin/sh
# Deliberately wrong baseline for the harness tests: emits a constant bogus
# payload regardless of the script and bars it is handed. The harness must
# detect the mismatch at bar 0 and withhold all timing output.
printf '{"values":["bogus"]}\n'
