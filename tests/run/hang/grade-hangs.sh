#!/bin/bash
# Stub verifier (/grade.sh) for the hang suite's grading run: a test suite that
# never returns, the shape of a deadlocked one (#899).
echo "grading started"
# When grading started, on the container's clock, for the test to time the
# phase itself rather than the whole run.
date +%s.%N > /output/task/grading-started
exec sleep 1000000
