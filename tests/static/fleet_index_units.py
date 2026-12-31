"""Unit tests for containers/scripts/fleet-index.py's label reading.

Run by tests/static/fleet_index.rs with `python3 -I`: no network, no registry.
The script is loaded as it is; only the tree it reads Dockerfiles from is a
temporary one."""

import importlib.util
import os
import tempfile
import unittest

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))


def load():
    spec = importlib.util.spec_from_file_location(
        "fleet_index", os.path.join(ROOT, "containers", "scripts", "fleet-index.py")
    )
    m = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(m)
    return m


FLEET = load()
TREE = FLEET.CONTAINERS


class Labels(unittest.TestCase):
    def labels(self, dockerfile):
        with tempfile.TemporaryDirectory() as tree:
            os.makedirs(os.path.join(tree, "benchmarks", "x"))
            with open(os.path.join(tree, "benchmarks", "x", "Dockerfile"), "w") as f:
                f.write(dockerfile)
            FLEET.CONTAINERS = tree
            return FLEET.labels("benchmarks", "x")

    def test_declared_defaults_reach_the_index(self):
        # benchmarks rule 24n: what a benchmark with no chart preset declares.
        want = {
            "eval.benchmark.cpu": "4",
            "eval.benchmark.memory": "8Gi",
            "eval.benchmark.timeout": "10800",
            "eval.benchmark.deadline_grace": "3900",
        }
        one_each = (
            'LABEL eval.benchmark.cpu="4"\n'
            'LABEL eval.benchmark.memory="8Gi"\n'
            'LABEL eval.benchmark.timeout="10800"\n'
            'LABEL eval.benchmark.deadline_grace="3900"\n'
        )
        self.assertEqual(self.labels(one_each), want)

    def test_every_label_of_one_instruction(self):
        # Docker sets each pair of `LABEL a="x" b="y"`; reading the line as one
        # label gave a="x\" b=\"y".
        got = self.labels(
            'LABEL eval.benchmark.cpu="4" eval.benchmark.memory="8Gi" '
            'eval.benchmark.timeout="10800"\n'
        )
        self.assertEqual(
            got,
            {
                "eval.benchmark.cpu": "4",
                "eval.benchmark.memory": "8Gi",
                "eval.benchmark.timeout": "10800",
            },
        )

    def test_a_value_interpolated_at_build_is_not_a_fact(self):
        got = self.labels(
            'LABEL eval.benchmark.timeout="${EVAL_AGENT_TIMEOUT}" eval.type="benchmark"\n'
        )
        self.assertEqual(got, {"eval.type": "benchmark"})

    def test_only_label_lines_and_only_eval_keys(self):
        got = self.labels(
            '# LABEL eval.benchmark.cpu="9"\n'
            "RUN echo 'LABEL eval.benchmark.memory=\"1Gi\"'\n"
            'LABEL org.opencontainers.image.source="x" eval.type="benchmark"\n'
            'LABEL eval.agent.description="pairs with eval.benchmark.agent=native only"\n'
        )
        self.assertEqual(
            got,
            {
                "eval.agent.description": "pairs with eval.benchmark.agent=native only",
                "eval.type": "benchmark",
            },
        )

    def test_a_value_is_read_as_docker_quotes_it(self):
        # An escaped quote does not end a value, and a pair inside another value is
        # that value's text, not a label.
        got = self.labels(
            'LABEL eval.benchmark.description="Run the \\"solver\\" offline"\n'
            "LABEL org.opencontainers.image.description='see eval.benchmark.cpu=\"42\"' "
            'eval.type="benchmark"\n'
        )
        self.assertEqual(
            got,
            {
                "eval.benchmark.description": 'Run the "solver" offline',
                "eval.type": "benchmark",
            },
        )

    def test_an_instruction_continued_on_the_next_line(self):
        # Docker joins a line ending in `\` to the next, with or without a space
        # before it, and drops a comment between them.
        want = {"eval.benchmark.cpu": "4", "eval.benchmark.memory": "8Gi"}
        for dockerfile in (
            'LABEL eval.benchmark.cpu="4" \\\n  eval.benchmark.memory="8Gi"\n',
            'LABEL eval.benchmark.cpu="4"\\\n  eval.benchmark.memory="8Gi"\n',
            'LABEL \\\n  eval.benchmark.cpu="4" \\\n'
            "  # the limit, not the request\n"
            '  eval.benchmark.memory="8Gi"\n',
        ):
            with self.subTest(dockerfile=dockerfile):
                self.assertEqual(self.labels(dockerfile), want)

    def test_a_comment_is_not_continued(self):
        got = self.labels('# a note \\\nLABEL eval.type="benchmark"\n')
        self.assertEqual(got, {"eval.type": "benchmark"})

    def test_an_escaped_backslash_does_not_continue_a_line(self):
        # `\\` at the end is an escaped backslash: Docker sets X to `a\` and reads
        # the LABEL as an instruction of its own.
        got = self.labels('ENV X=a\\\\\nLABEL eval.type="benchmark"\n')
        self.assertEqual(got, {"eval.type": "benchmark"})

    def test_a_value_naming_a_variable_is_not_a_fact(self):
        got = self.labels(
            'LABEL eval.benchmark.cpu=$CPU eval.benchmark.memory="$MEM" '
            'eval.type="benchmark"\n'
        )
        self.assertEqual(got, {"eval.type": "benchmark"})

    def test_a_dollar_naming_no_variable_is_kept(self):
        got = self.labels('LABEL eval.benchmark.description="Price in $/task"\n')
        self.assertEqual(got, {"eval.benchmark.description": "Price in $/task"})

    def test_the_one_label_of_the_legacy_form(self):
        # `LABEL key value` sets one label, whose value is the rest of the line.
        got = self.labels("LABEL eval.benchmark.description see eval.type=benchmark\n")
        self.assertEqual(got, {"eval.benchmark.description": "see eval.type=benchmark"})


class Tree(unittest.TestCase):
    def test_no_benchmark_here_declares_its_k8s_defaults(self):
        # benchmarks rule 24p: one here keeps them in its preset, which every
        # launcher reads; a value interpolated at build is no declared default.
        FLEET.CONTAINERS = TREE
        declared = {
            "eval.benchmark.cpu",
            "eval.benchmark.memory",
            "eval.benchmark.timeout",
            "eval.benchmark.deadline_grace",
        }
        found = {
            name: sorted(declared & set(FLEET.labels("benchmarks", name)))
            for name in FLEET.components("benchmarks")
        }
        self.assertTrue(found)
        self.assertEqual({name: keys for name, keys in found.items() if keys}, {})


if __name__ == "__main__":
    unittest.main()
