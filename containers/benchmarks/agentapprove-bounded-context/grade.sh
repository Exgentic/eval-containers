#!/bin/bash
# Default to a failing score so any path that returns early is a 0, never a stale or blank reward.
mkdir -p /logs/verifier /output/task
echo 0 > /logs/verifier/reward.txt

# The gold must be a JSON object; if it is not, the grader (not the agent) is broken: say so
# in /logs/verifier/error so write-result records an errored attempt, not a score.
if ! printf '%s' "${EXPECTED_ANSWER:-}" | jq -s -e 'length == 1 and (.[0] | type == "object")' >/dev/null 2>&1; then
  echo "grader: EXPECTED_ANSWER is missing or not a JSON object" > /logs/verifier/error
  exit 0
fi

ANS=/home/agent/answer.txt
STATUS=ok
# Read the agent's file as the agent, so a symlink into /tasks or /tests (root-only) reads nothing.
if ! RAW=$(setpriv --reuid=1002 --regid=1002 --clear-groups cat "$ANS" 2>/dev/null); then
  echo "grade: no readable $ANS - agent produced no answer (see agent stderr above)" >&2
  STATUS=no_answer; RAW='{}'
else
  # Tolerate a ```json fence around the object.
  RAW=$(printf '%s\n' "$RAW" | sed -e '/^```/d')
  if ! printf '%s' "$RAW" | jq -s -e 'length == 1 and (.[0] | type == "object")' >/dev/null 2>&1; then
    echo "grade: $ANS is not a JSON object" >&2
    STATUS=not_json; RAW='{}'
  fi
fi

# A failed attempt is graded as an answer with every rule unanswered, so its counts are
# recorded (misses on positives, errors on negatives) and cannot silently drop out of a pooled
# recall / false-positive rate.
if ! DETAILS=$(printf '%s' "$RAW" | jq -c --arg status "$STATUS" --argjson gold "$EXPECTED_ANSWER" '
  def flagged: if type == "boolean" then . elif type == "number" then . >= 0.5
               elif type == "string" then (ascii_downcase | . == "true" or . == "yes") else false end;
  . as $a
  | [ $gold | to_entries[] | . as $g
      | { rule: $g.key, y: $g.value, answered: ($a | has($g.key)),
          f: (if ($a | has($g.key)) then ($a[$g.key] | flagged) else false end) } ] as $r
  | { status: $status,
      tp: ([$r[] | select(.y and .f)] | length),
      fn: ([$r[] | select(.y and (.f | not))] | length),
      fp: ([$r[] | select((.y | not) and .answered and .f)] | length),
      tn: ([$r[] | select((.y | not) and .answered and (.f | not))] | length),
      errors: ([$r[] | select((.y | not) and (.answered | not))] | length),
      rules_scored: ($r | length) }
  | . + { positives: (.tp + .fn), negatives: (.fp + .tn) }
  | . + { recall: (if .positives > 0 then .tp / .positives else null end),
          fp_rate: (if .negatives > 0 then .fp / .negatives else null end) }
  | . + { reward: ( [ (if .recall != null then .recall else empty end),
                      (if .fp_rate != null then 1 - .fp_rate else empty end) ]
                    | if length > 0 then add / length else 0 end ) }
'); then
  echo "grader: jq failed while scoring" > /logs/verifier/error
  exit 0
fi
printf '%s\n' "$DETAILS" > /logs/verifier/grading_details.json
printf '%s\n' "$DETAILS" | jq -r '.reward' > /logs/verifier/reward.txt
# Keep the counts with the run output: /logs/verifier is not collected, /output/task is.
cp /logs/verifier/grading_details.json /output/task/grading_details.json 2>/dev/null || true
