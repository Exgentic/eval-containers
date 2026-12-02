"""Materialize LakeQA-mini at build time: tasks -> /tasks/all.jsonl, data lake -> /lake.

Tasks come from the upstream repo tarball at a pinned commit (BENCHMARK_VERSION).
The lake is every object under the dataset folders the mini tasks reference,
fetched anonymously from the public S3 bucket and laid out with the bucket's own
relative paths (/lake/datagov/<dataset>/..., /lake/wikipedia/<page>/...). S3 has
no revision for these objects, so the build pins the expected file count and
byte total and fails if the bucket drifted.

Usage: python3 fetch_lake.py <repo-dir> <expected-files> <expected-bytes> [<first-n-tasks>]

<first-n-tasks> builds a smaller dev image (the first N tasks and only their
dataset folders); the pinned file/byte check applies to the full build only.
"""

import concurrent.futures as cf
import glob
import html
import json
import os
import re
import sys
import time
import urllib.parse
import urllib.request

BUCKET_URL = "https://lakeqa-yc4103-datalake.s3.amazonaws.com/"
SPLIT = "lakeqa_mini"


def natural_key(path):
    return [int(t) if t.isdigit() else t for t in re.split(r"(\d+)", path)]


def get(url, tries=6):
    for i in range(tries):
        try:
            with urllib.request.urlopen(url, timeout=120) as r:
                return r.read()
        except Exception as e:  # noqa: BLE001 - retry any transient fetch error
            if i == tries - 1:
                raise
            print(f"retry {i + 1} {url}: {e}", file=sys.stderr)
            time.sleep(2 * (i + 1))


def list_prefix(prefix):
    out, token = [], None
    while True:
        q = {"list-type": "2", "prefix": prefix}
        if token:
            q["continuation-token"] = token
        body = get(BUCKET_URL + "?" + urllib.parse.urlencode(q)).decode()
        out += [
            (html.unescape(k), int(s))
            for k, s in re.findall(r"<Key>(.*?)</Key>.*?<Size>(\d+)</Size>", body, re.S)
        ]
        m = re.search(r"<NextContinuationToken>(.*?)</NextContinuationToken>", body)
        if not m:
            return out
        token = m.group(1)


def download(item):
    key, size = item
    dest = os.path.join("/lake", key)
    os.makedirs(os.path.dirname(dest), exist_ok=True)
    for i in range(6):
        try:
            urllib.request.urlretrieve(BUCKET_URL + urllib.parse.quote(key), dest)
            if os.path.getsize(dest) == size:
                return size
            raise IOError(f"size {os.path.getsize(dest)} != {size}")
        except Exception as e:  # noqa: BLE001
            if i == 5:
                raise
            print(f"retry {i + 1} {key}: {e}", file=sys.stderr)
            time.sleep(2 * (i + 1))


def main():
    repo, want_files, want_bytes = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
    first_n = int(sys.argv[4]) if len(sys.argv) > 4 and sys.argv[4] else None
    files = sorted(glob.glob(f"{repo}/{SPLIT}/*/*.json"), key=natural_key)[:first_n]
    os.makedirs("/tasks", exist_ok=True)
    prefixes = set()
    with open("/tasks/all.jsonl", "w") as out:
        for f in files:
            t = json.load(open(f))
            rel = os.path.relpath(f, repo)
            out.write(
                json.dumps(
                    {
                        "id": rel,  # upstream task path, e.g. lakeqa_mini/k-1-d-1/task_1.json
                        "question_id": t["question_id"],
                        "problem": t["question"],
                        "answer": str(t["answer"]),
                    }
                )
                + "\n"
            )
            prefixes |= {"/".join(k.split("/")[:2]) + "/" for k in t["datasets_used"]}
    print(f"tasks={len(files)} dataset folders={len(prefixes)}")

    with cf.ThreadPoolExecutor(16) as ex:
        objects = sorted({o for r in ex.map(list_prefix, sorted(prefixes)) for o in r})
    total = sum(s for _, s in objects)
    if first_n is None and (len(objects) != want_files or total != want_bytes):
        raise SystemExit(
            f"lake drifted: {len(objects)} files / {total} bytes, "
            f"expected {want_files} / {want_bytes}"
        )
    with cf.ThreadPoolExecutor(16) as ex:
        got = sum(ex.map(download, objects))
    print(f"lake: {len(objects)} files, {got / 1e9:.2f} GB")


if __name__ == "__main__":
    main()
