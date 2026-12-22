#!/bin/bash
# Stub agent (/run.sh) for the hang suite's late run: it never calls the model
# and ignores the stop signal, so EVAL_TIMEOUT's stop takes its whole grace.
trap '' TERM
while :; do sleep 1; done
