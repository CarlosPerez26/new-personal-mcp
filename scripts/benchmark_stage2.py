#!/usr/bin/env python3
"""Reproducible Stage 2 benchmark & expand_context smoke test against pinned external repos."""
import json
import os
import subprocess
import sys
import tempfile
import time

REPOS = [
    ("OpenGeometry", "https://github.com/OpenGeometry-io/OpenGeometry.git", "7beed5c"),
    ("cadcraft", "https://github.com/storytold/cadcraft.git", "8273ef2"),
    ("gin", "https://github.com/gin-gonic/gin.git", "be25bc2"),
]

REPO_ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BIN_PATH = os.path.join(REPO_ROOT, "target", "release", "new-personal-mcp")
BENCH_DIR = os.environ.get("BENCH_DIR", "/tmp/bench")


def ensure_repo(name: str, url: str, commit: str) -> str:
    os.makedirs(BENCH_DIR, exist_ok=True)
    target = os.path.join(BENCH_DIR, name)
    if not os.path.isdir(os.path.join(target, ".git")):
        subprocess.run(
            ["git", "clone", "--depth", "1", url, target],
            check=True,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
    return target


def run_benchmark():
    if not os.path.isfile(BIN_PATH):
        print(f"Release binary not found at {BIN_PATH}; building...", file=sys.stderr)
        subprocess.run(["cargo", "build", "--release"], cwd=REPO_ROOT, check=True)

    results = []
    for name, url, commit in REPOS:
        rpath = ensure_repo(name, url, commit)
        ext = tempfile.mkdtemp(prefix=f"stage2_bench_{name}_")
        subprocess.run(
            [
                BIN_PATH,
                "call",
                "profile_init",
                json.dumps(
                    {
                        "repo_path": rpath,
                        "project_id": f"bench-{name}",
                        "storage_mode": "external",
                        "external_dir": ext,
                    }
                ),
            ],
            check=True,
            stdout=subprocess.DEVNULL,
        )

        t0 = time.perf_counter()
        offset = 0
        total_files = 0
        total_blocks = 0
        total_refs = 0
        resolved_refs = 0
        sample_target = None

        while True:
            out = subprocess.check_output(
                [
                    BIN_PATH,
                    "call",
                    "inspect_blocks",
                    json.dumps({"repo_path": rpath, "max_files": 500, "offset": offset}),
                ]
            )
            data = json.loads(out)["data"]
            files = data.get("files", [])
            total_files += len(files)
            for f in files:
                blocks = f.get("blocks", [])
                total_blocks += len(blocks)
                if sample_target is None and blocks and f.get("static_references"):
                    sample_target = blocks[0]["symbol_identity"]
                for sr in f.get("static_references", []):
                    total_refs += 1
                    if sr.get("resolution_status") == "resolved_static":
                        resolved_refs += 1
            if not data.get("has_more"):
                break
            offset = data["next_offset"]

        dt_ms = (time.perf_counter() - t0) * 1000.0
        total_items = total_blocks + total_refs

        # Smoke test expand_context on the real repo with max_scan_files=100
        exp_t0 = time.perf_counter()
        exp_out = subprocess.check_output(
            [
                BIN_PATH,
                "call",
                "expand_context",
                json.dumps(
                    {
                        "repo_path": rpath,
                        "target": sample_target or "",
                        "direction": "both",
                        "depth": 2,
                        "max_scan_files": 100,
                    }
                ),
            ]
        )
        exp_dt_ms = (time.perf_counter() - exp_t0) * 1000.0
        exp_json = json.loads(exp_out)
        exp_data = exp_json["data"]

        results.append(
            {
                "repo": name,
                "commit": commit,
                "files": total_files,
                "blocks": total_blocks,
                "refs": total_refs,
                "resolved_static": resolved_refs,
                "inspect_ms": round(dt_ms, 1),
                "ms_per_block": round(dt_ms / total_blocks, 3) if total_blocks else 0.0,
                "ms_per_unit_or_ref": round(dt_ms / total_items, 3) if total_items else 0.0,
                "expand_target": sample_target,
                "expand_ok": exp_json.get("ok", False),
                "expand_ms": round(exp_dt_ms, 1),
                "expand_ast_scanned": exp_data.get("ast_files_scanned", 0),
                "expand_nodes": len(exp_data.get("nodes", [])),
                "expand_relations": len(exp_data.get("relations", [])),
            }
        )

    print(json.dumps(results, indent=2))


if __name__ == "__main__":
    run_benchmark()
