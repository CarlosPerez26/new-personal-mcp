#!/usr/bin/env python3
"""Reproducible Stage 2 benchmark & expand_context verification against pinned external repos."""
import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time

REPOS = [
    (
        "OpenGeometry",
        "https://github.com/OpenGeometry-io/OpenGeometry.git",
        "7beed5c540133a88ecd49c6229f9640a361df77a",
    ),
    (
        "cadcraft",
        "https://github.com/storytold/cadcraft.git",
        "8273ef22d6170d81c2aeec8bcf5d53d9f8c02ff0",
    ),
    (
        "gin",
        "https://github.com/gin-gonic/gin.git",
        "be25bc22a6b1ac7a4567a049627923f00004909d",
    ),
]

REPO_ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BIN_PATH = os.path.join(REPO_ROOT, "target", "release", "new-personal-mcp")
BENCH_DIR = os.environ.get("BENCH_DIR", "/tmp/bench")


def git_head(path: str) -> str:
    return (
        subprocess.check_output(["git", "-C", path, "rev-parse", "HEAD"], text=True)
        .strip()
    )


def check_clean_workspace(path: str, allow_dirty: bool) -> bool:
    status = subprocess.check_output(
        ["git", "-C", path, "status", "--porcelain"], text=True
    ).strip()
    is_dirty = len(status) > 0
    if is_dirty and not allow_dirty:
        raise RuntimeError(
            "Workspace has uncommitted changes. Commit first or pass --allow-dirty for experimental runs."
        )
    return is_dirty


def sha256_file(path: str) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


def ensure_repo(name: str, url: str, commit: str) -> str:
    os.makedirs(BENCH_DIR, exist_ok=True)
    target = os.path.join(BENCH_DIR, name)
    if not os.path.isdir(os.path.join(target, ".git")):
        os.makedirs(target, exist_ok=True)
        subprocess.run(["git", "-C", target, "init"], check=True, stdout=subprocess.DEVNULL)
        subprocess.run(
            ["git", "-C", target, "remote", "add", "origin", url],
            check=True,
            stdout=subprocess.DEVNULL,
        )
        subprocess.run(
            ["git", "-C", target, "fetch", "--depth", "1", "origin", commit],
            check=True,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        subprocess.run(
            ["git", "-C", target, "checkout", "--detach", "FETCH_HEAD"],
            check=True,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
    else:
        current = git_head(target)
        if current != commit:
            subprocess.run(
                ["git", "-C", target, "fetch", "--depth", "1", "origin", commit],
                check=True,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )
            subprocess.run(
                ["git", "-C", target, "checkout", "--detach", "FETCH_HEAD"],
                check=True,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )

    actual = git_head(target)
    if actual != commit:
        raise RuntimeError(
            f"{name}: HEAD mismatch! expected {commit}, got {actual}"
        )
    return target


def run_benchmark():
    allow_dirty = "--allow-dirty" in sys.argv[1:]
    is_dirty = check_clean_workspace(REPO_ROOT, allow_dirty)

    # Always build release binary from current workspace so it matches REPO_ROOT HEAD
    subprocess.run(
        ["cargo", "build", "--release"],
        cwd=REPO_ROOT,
        check=True,
        stdout=subprocess.DEVNULL,
    )
    if not os.path.isfile(BIN_PATH):
        raise RuntimeError(f"Release binary missing at {BIN_PATH}")

    mcp_commit = git_head(REPO_ROOT)
    rustc_version = subprocess.check_output(["rustc", "--version"], text=True).strip()
    cargo_lock_sha = sha256_file(os.path.join(REPO_ROOT, "Cargo.lock"))

    results = []
    for name, url, commit in REPOS:
        rpath = ensure_repo(name, url, commit)
        ext = tempfile.mkdtemp(prefix=f"stage2_bench_{name}_")
        try:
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
                    for sr in f.get("static_references", []):
                        total_refs += 1
                        if sr.get("resolution_status") == "resolved_static":
                            resolved_refs += 1
                            if sample_target is None and "::" in sr.get("from_ref", ""):
                                sample_target = sr["from_ref"]
                if not data.get("has_more"):
                    break
                offset = data["next_offset"]

            dt_ms = (time.perf_counter() - t0) * 1000.0
            total_items = total_blocks + total_refs

            if not sample_target:
                raise RuntimeError(f"{name}: no resolved_static target found for expand_context")

            exp_t0 = time.perf_counter()
            exp_out = subprocess.check_output(
                [
                    BIN_PATH,
                    "call",
                    "expand_context",
                    json.dumps(
                        {
                            "repo_path": rpath,
                            "target": sample_target,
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
            nodes_count = len(exp_data.get("nodes", []))
            rels_count = len(exp_data.get("relations", []))
            scanned_count = exp_data.get("ast_files_scanned", 0)

            if not exp_json.get("ok"):
                raise RuntimeError(f"{name}: expand_context returned ok=false")
            if nodes_count < 2 or rels_count < 1:
                raise RuntimeError(
                    f"{name}: expand_context returned trivial graph (nodes={nodes_count}, relations={rels_count}) for {sample_target}"
                )
            if scanned_count > 100:
                raise RuntimeError(
                    f"{name}: expand_context exceeded max_scan_files=100 (scanned={scanned_count})"
                )

            results.append(
                {
                    "mcp_commit": mcp_commit,
                    "mcp_dirty": is_dirty,
                    "rustc_version": rustc_version,
                    "cargo_lock_sha256": cargo_lock_sha,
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
                    "expand_ok": True,
                    "expand_ms": round(exp_dt_ms, 1),
                    "expand_ast_scanned": scanned_count,
                    "expand_nodes": nodes_count,
                    "expand_relations": rels_count,
                }
            )
        finally:
            shutil.rmtree(ext, ignore_errors=True)

    print(json.dumps(results, indent=2))


if __name__ == "__main__":
    run_benchmark()
