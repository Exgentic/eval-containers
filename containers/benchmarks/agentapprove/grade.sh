#!/bin/bash
mkdir -p /logs/verifier
ANS=/home/agent/answer.txt
if [ ! -f "$ANS" ]; then
  echo "grade: no $ANS - agent produced no answer (see agent stderr above); scoring 0" >&2
  echo 0 > /logs/verifier/reward.txt; exit 0
fi
# Tolerate a ```json fence around the object.
RAW=$(sed -e '/^```/d' "$ANS")
if ! printf '%s' "$RAW" | jq -e 'type == "object"' >/dev/null 2>&1; then
  echo "grade: $ANS is not a JSON object; scoring 0" >&2
  echo 0 > /logs/verifier/reward.txt; exit 0
fi
printf '%s' "$RAW" | jq -c --argjson gold "$EXPECTED_ANSWER" '
  def flagged: if type == "boolean" then . elif type == "number" then . >= 0.5
               elif type == "string" then (ascii_downcase | . == "true" or . == "yes") else false end;
  . as $a
  | [ $gold | to_entries[] | . as $g
      | { rule: $g.key, y: $g.value, answered: ($a | has($g.key)),
          f: (if ($a | has($g.key)) then ($a[$g.key] | flagged) else false end) } ] as $r
  | { tp: ([$r[] | select(.y and .f)] | length),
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
' > /logs/verifier/grading_details.json
jq -r '.reward' /logs/verifier/grading_details.json > /logs/verifier/reward.txt
# Keep the counts with the run output: /logs/verifier is not collected, /output/task is.
mkdir -p /output/task && cp /logs/verifier/grading_details.json /output/task/grading_details.json 2>/dev/null || true
