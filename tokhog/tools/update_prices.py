#!/usr/bin/env python3
"""Rebuild crates/core/data/prices.tsv from LiteLLM's public price list.

Usage: python3 tools/update_prices.py model_prices_and_context_window.json

Get the input file from
https://raw.githubusercontent.com/BerriAI/litellm/main/model_prices_and_context_window.json
(MIT licensed, see THIRD_PARTY.md). The rows in EXTRA were read by hand from
the vendors' own price pages, because LiteLLM does not carry them.
"""
import json
import pathlib
import sys
from datetime import datetime

# First provider wins when two list the same model name.
PROVIDERS = ["anthropic", "openai", "gemini", "xai", "deepseek", "moonshot",
             "zai", "minimax", "dashscope", "qwen_ai_platform", "mistral",
             "meta", "xiaomi_mimo"]
MODES = {"chat", "responses", "completion"}
SKIP = ("audio", "image", "tts", "live", "realtime", "lyria", "genie",
        "robotics", "embedding", "container", "learnlm", "transcribe", "ft:")
BASE = {
    "input": "input_cost_per_token",
    "output": "output_cost_per_token",
    "read": "cache_read_input_token_cost",
    "write": "cache_creation_input_token_cost",
    "write1h": "cache_creation_input_token_cost_above_1hr",
}
# Fast mode at twice the standard price: Anthropic's price page, 2026-12-24.
ANTHROPIC_FAST = {"claude-fable-5-2", "claude-mythos-5-2", "claude-opus-5-6",
                  "claude-opus-5-5", "claude-opus-5"}
# model, from, above, input, output, read, write, write1h, fast, ultrafast, flex
EXTRA = [
    # Anthropic price page, 2026-12-24 (retired models still in older logs).
    ("claude-opus-4-1", 0, 0, 15, 75, 1.5, 18.75, 30, 1, 1, 1),
    ("claude-opus-4", 0, 0, 15, 75, 1.5, 18.75, 30, 1, 1, 1),
    ("claude-sonnet-4", 0, 0, 3, 15, 0.3, 3.75, 6, 1, 1, 1),
    # OpenCode's price page, 2026-12-24: free there, "for a limited time". It
    # marks such models with "-free"; the name "*-free" stands for all of them.
    ("big-pickle", 0, 0, 0, 0, 0, 0, 0, 1, 1, 1),
    ("*-free", 0, 0, 0, 0, 0, 0, 0, 1, 1, 1),
    # Google price page: half price through 2026-11-30.
    ("gemini-4-argon", 0, 0, 2, 10, 0.1, 2, 2, 1, 1, 1),
]
ARGON_FULL_PRICE_FROM = int(datetime.fromisoformat("2026-12-01T08:00:00+00:00").timestamp())


def usd(value):
    return round(value * 1e6, 6)


def row(name, since, above, price, speeds):
    inp = price["input"]
    read = price.get("read")
    write = price.get("write")
    write1h = price.get("write1h")
    read = inp if read is None else read
    write = inp if write is None else write
    write1h = write if write1h is None else write1h
    return (name, since, above, *(usd(v) for v in
            (inp, price["output"], read, write, write1h)), *speeds)


def speeds(entry, name):
    base = entry["input_cost_per_token"]

    def ratio(suffix):
        other = entry.get("input_cost_per_token_" + suffix)
        return round(other / base, 4) if other and base else 1

    fast = 2 if name in ANTHROPIC_FAST else ratio("priority")
    return fast, ratio("ultrafast"), ratio("flex")


def rows_for(name, entry, since):
    out = []
    mult = speeds(entry, name)
    if entry.get("tiered_pricing"):
        for tier in entry["tiered_pricing"]:
            if "range" not in tier or "input_cost_per_token" not in tier:
                continue
            price = {k: tier.get(v) for k, v in BASE.items()}
            out.append(row(name, since, int(tier["range"][0]), price, mult))
        return out
    price = {k: entry.get(v) for k, v in BASE.items()}
    out.append(row(name, since, 0, price, mult))
    for limit in (100, 128, 200, 256, 272):
        tail = f"_above_{limit}k_tokens"
        if BASE["input"] + tail in entry:
            long = {k: entry.get(v + tail, price[k]) for k, v in BASE.items()}
            out.append(row(name, since, limit * 1000, long, mult))
    return out


def main():
    data = json.loads(pathlib.Path(sys.argv[1]).read_text())
    seen, rows = set(), []
    for provider in PROVIDERS:
        for key, entry in sorted(data.items()):
            if entry.get("litellm_provider") != provider or entry.get("mode") not in MODES:
                continue
            name = key.split("/")[-1].lower()
            tiers = entry.get("tiered_pricing")
            if any(s in key for s in SKIP) or name in seen:
                continue
            if entry.get("input_cost_per_token") is None:
                if not tiers or "input_cost_per_token" not in tiers[0]:
                    continue
                entry = {**entry, "input_cost_per_token": tiers[0]["input_cost_per_token"],
                         "output_cost_per_token": tiers[0]["output_cost_per_token"]}
            if entry.get("output_cost_per_token") is None:
                continue
            seen.add(name)
            start = ARGON_FULL_PRICE_FROM if name == "gemini-4-argon" else 0
            rows += rows_for(name, entry, start)
            for change in entry.get("scheduled_pricing", []):
                when = datetime.fromisoformat(change["effective_at"].replace("Z", "+00:00"))
                rows += rows_for(name, {**entry, **change}, int(when.timestamp()))
    have = {(r[0], r[1], r[2]) for r in rows}
    rows += [r for r in EXTRA if (r[0], r[1], r[2]) not in have]
    rows.sort(key=lambda r: (r[0], r[1], r[2]))
    out = pathlib.Path(__file__).parent.parent / "crates/core/data/prices.tsv"
    with out.open("w", newline="\n") as f:
        f.write("# USD per million tokens. Generated by tools/update_prices.py; do not edit by hand.\n")
        f.write("# model\tfrom_unix\tprompt_above\tinput\toutput\tcache_read\tcache_write"
                "\tcache_write_1h\tfast_x\tultrafast_x\tflex_x\n")
        for r in rows:
            f.write("\t".join(f"{v:g}" if isinstance(v, float) else str(v) for v in r) + "\n")
    print(f"{len(rows)} rows, {len({r[0] for r in rows})} models")


main()
