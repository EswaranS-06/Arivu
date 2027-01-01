#!/usr/bin/env python3
"""Check the made-up Arivu test data in this folder. Standard library only.

Exits 0 when every check passes, 1 otherwise.
"""

import json
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
MEMORIES = os.path.join(HERE, "memories.jsonl")
QUESTIONS = os.path.join(HERE, "questions.jsonl")
MISSING = os.path.join(HERE, "missing_links.json")

LINK_RE = re.compile(r"\[\[([^\[\]]+)\]\]")
TAMIL_RE = re.compile(r"[\u0B80-\u0BFF]")

EXPECT_MEMORIES = 200
EXPECT_QUESTIONS = 50
KIND_TARGETS = {"words": 15, "meaning": 25, "tamil": 5, "exact": 5}
KIND_TOLERANCE = 2
LONG_MIN, LONG_MAX = 500, 900
SHORT_MIN, SHORT_MAX = 40, 300
LONG_TARGET_MIN, LONG_TARGET_MAX = 8, 12
TAMIL_TARGET_MIN, TAMIL_TARGET_MAX = 6, 10

failures = []


def fail(msg):
    failures.append(msg)


def load_jsonl(path):
    rows = []
    with open(path, encoding="utf-8") as handle:
        for number, line in enumerate(handle, 1):
            line = line.rstrip("\n")
            if not line.strip():
                fail(f"{os.path.basename(path)} line {number}: blank line")
                continue
            try:
                rows.append((number, json.loads(line)))
            except json.JSONDecodeError as error:
                fail(f"{os.path.basename(path)} line {number}: invalid JSON ({error})")
    return rows


def word_count(text):
    return len(text.split())


def main():
    for path in (MEMORIES, QUESTIONS, MISSING):
        if not os.path.isfile(path):
            fail(f"missing file: {path}")
    if failures:
        return report()

    memory_rows = load_jsonl(MEMORIES)
    question_rows = load_jsonl(QUESTIONS)
    with open(MISSING, encoding="utf-8") as handle:
        try:
            missing_titles = json.load(handle)
        except json.JSONDecodeError as error:
            fail(f"missing_links.json: invalid JSON ({error})")
            return report()

    # Memories: count, shape, unique ids and titles.
    memories = []
    for number, row in memory_rows:
        if set(row) != {"id", "title", "body"}:
            fail(f"memories line {number}: keys must be id, title, body")
            continue
        memories.append(row)
    if len(memories) != EXPECT_MEMORIES:
        fail(f"memories: expected {EXPECT_MEMORIES} lines, found {len(memories)}")

    ids = [m["id"] for m in memories]
    if len(set(ids)) != len(ids):
        fail("memories: duplicate ids")
    id_pattern = re.compile(r"^m\d{3}$")
    for mid in ids:
        if not id_pattern.match(mid):
            fail(f"memories: bad id format {mid!r}")

    titles = [m["title"] for m in memories]
    folded = [t.casefold().strip() for t in titles]
    seen = set()
    for title in folded:
        if title in seen:
            fail(f"memories: duplicate title (ignoring case): {title!r}")
        seen.add(title)
    title_set = set(titles)
    title_fold_map = {t.casefold().strip(): t for t in titles}

    # Word ranges. Long memories (with ## headings) must be 500-900 words;
    # all others must be 40-300 words.
    long_ids, tamil_ids = [], []
    for m in memories:
        body = m["body"]
        count = word_count(body)
        is_long = "## " in body
        if is_long:
            long_ids.append(m["id"])
            if not (LONG_MIN <= count <= LONG_MAX):
                fail(f"{m['id']}: long body has {count} words (need {LONG_MIN}-{LONG_MAX})")
        else:
            if not (SHORT_MIN <= count <= SHORT_MAX):
                fail(f"{m['id']}: body has {count} words (need {SHORT_MIN}-{SHORT_MAX})")
        if TAMIL_RE.search(body) or TAMIL_RE.search(m["title"]):
            tamil_ids.append(m["id"])

    if not (LONG_TARGET_MIN <= len(long_ids) <= LONG_TARGET_MAX):
        fail(f"long memories: {len(long_ids)} found, expected about 10")
    if not (TAMIL_TARGET_MIN <= len(tamil_ids) <= TAMIL_TARGET_MAX):
        fail(f"tamil memories: {len(tamil_ids)} found, expected about 8")

    # Links: every [[link]] must be a real title or listed as missing.
    missing_set = set(missing_titles)
    if len(missing_titles) != len(missing_set):
        fail("missing_links.json: duplicate entries")
    if not (5 <= len(missing_titles) <= 10):
        fail(f"missing_links.json: {len(missing_titles)} entries, need 5-10")
    for title in missing_titles:
        if title in title_set:
            fail(f"missing_links.json: {title!r} exists as a real memory title")

    linked_missing = set()
    for m in memories:
        for target in LINK_RE.findall(m["body"]):
            if target in title_set:
                continue
            if target in missing_set:
                linked_missing.add(target)
                continue
            fail(f"{m['id']}: link [[{target}]] is neither a title nor in missing_links.json")
    for title in missing_titles:
        if title not in linked_missing:
            fail(f"missing_links.json: {title!r} is never linked")

    # Questions: count, kinds, answers, exact titles, Tamil answers.
    questions = []
    for number, row in question_rows:
        if set(row) != {"id", "question", "answers", "kind"}:
            fail(f"questions line {number}: keys must be id, question, answers, kind")
            continue
        questions.append(row)
    if len(questions) != EXPECT_QUESTIONS:
        fail(f"questions: expected {EXPECT_QUESTIONS} lines, found {len(questions)}")

    q_ids = [q["id"] for q in questions]
    if len(set(q_ids)) != len(q_ids):
        fail("questions: duplicate ids")

    memory_by_id = {m["id"]: m for m in memories}
    kind_counts = {k: 0 for k in KIND_TARGETS}
    for q in questions:
        kind = q["kind"]
        if kind not in KIND_TARGETS:
            fail(f"{q['id']}: unknown kind {kind!r}")
            continue
        kind_counts[kind] += 1
        answers = q["answers"]
        if not isinstance(answers, list) or not answers:
            fail(f"{q['id']}: answers must be a non-empty list")
            continue
        for answer in answers:
            if answer not in memory_by_id:
                fail(f"{q['id']}: answer id {answer!r} does not exist")
        if kind == "exact":
            matches = [a for a in answers if a in memory_by_id]
            if not any(
                memory_by_id[a]["title"].casefold() in q["question"].casefold()
                for a in matches
            ):
                fail(f"{q['id']}: exact question does not contain the answer's title")
        if kind == "tamil":
            for a in answers:
                if a in memory_by_id and a not in tamil_ids:
                    fail(f"{q['id']}: tamil question answer {a} has no Tamil text")
        if not q["question"].strip().endswith(("?", "?")) and kind != "exact":
            pass  # wording is checked by hand, not by script

    for kind, target in KIND_TARGETS.items():
        if abs(kind_counts[kind] - target) > KIND_TOLERANCE:
            fail(f"questions: kind {kind!r} has {kind_counts[kind]}, expected about {target}")

    return report()


def report():
    if failures:
        print(f"FAILED: {len(failures)} problem(s)")
        for message in failures:
            print(f"  - {message}")
        return 1
    print("PASSED: all data checks")
    return 0


if __name__ == "__main__":
    sys.exit(main())
