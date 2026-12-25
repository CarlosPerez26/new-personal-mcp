use crate::ast::{select_ast_adapter, CoverageReport, StaticReference, UnresolvedItem};
use crate::git_util::sha256_bytes;
use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

#[derive(Debug, Clone, Serialize)]
pub struct ExtractedBlock {
    pub symbol: String,
    pub symbol_identity: String,
    pub kind: String,
    pub node_type: String,
    pub parent_symbol: Option<String>,
    pub visibility: Option<String>,
    pub line_start: usize,
    pub line_end: usize,
    pub byte_start: usize,
    pub byte_end: usize,
    pub block_sha256: String,
    pub signature: String,
}

pub fn is_framework_or_config_file(rel_path: &str) -> bool {
    let file_name = Path::new(rel_path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(rel_path);
    let lower = file_name.to_lowercase();
    if lower.starts_with('.') {
        return true;
    }
    if lower.ends_with(".db")
        || lower.ends_with(".db-wal")
        || lower.ends_with(".db-shm")
        || lower.ends_with(".sqlite")
        || lower.ends_with(".sqlite3")
        || lower.ends_with(".png")
        || lower.ends_with(".jpg")
        || lower.ends_with(".jpeg")
        || lower.ends_with(".gif")
        || lower.ends_with(".ico")
        || lower.ends_with(".tiff")
        || lower.ends_with(".tif")
        || lower.ends_with(".woff")
        || lower.ends_with(".woff2")
        || lower.ends_with(".wasm")
    {
        return true;
    }
    matches!(
        lower.as_str(),
        "package.json"
            | "package-lock.json"
            | "pnpm-lock.yaml"
            | "yarn.lock"
            | "cargo.toml"
            | "cargo.lock"
            | "tsconfig.json"
            | "jsconfig.json"
            | "vite.config.ts"
            | "vite.config.js"
            | "vitest.config.ts"
            | "vitest.config.js"
            | "svelte.config.js"
            | "svelte.config.ts"
            | "tailwind.config.js"
            | "tailwind.config.ts"
            | "postcss.config.js"
            | "index.html"
            | "dockerfile"
            | "makefile"
    )
}

#[derive(Debug, Clone, Serialize)]
pub struct FileBlocksReport {
    pub analyzer: String,
    pub file_path: String,
    pub file_sha256: String,
    pub total_lines: usize,
    pub reference_extraction_status: String,
    pub blocks: Vec<ExtractedBlock>,
    pub static_references: Vec<StaticReference>,
    pub unresolved_items: Vec<UnresolvedItem>,
    pub coverage: Option<CoverageReport>,
    pub unresolved: Vec<String>,
}

fn derive_reference_extraction_status(
    coverage: Option<&CoverageReport>,
    static_refs: &[StaticReference],
    unresolved_items: &[UnresolvedItem],
) -> String {
    match coverage {
        None => "not_supported_for_references".to_string(),
        Some(cov) if !cov.parsed_ok || cov.syntax_error_nodes > 0 || !unresolved_items.is_empty() => {
            "partial_with_unresolved".to_string()
        }
        Some(_) if static_refs.is_empty() => "none_found".to_string(),
        Some(_) => "analyzed_ok".to_string(),
    }
}

pub fn extract_file_blocks(repo_root: &Path, rel_path: &str) -> Result<FileBlocksReport, String> {
    let full = crate::git_util::resolve_safe_read_path(repo_root, rel_path)?;
    let raw_bytes = fs::read(&full)
        .map_err(|e| format!("Failed to read {}: {}", rel_path, e))?;
    let file_sha256 = sha256_bytes(&raw_bytes);
    Ok(extract_file_blocks_from_bytes(rel_path, &raw_bytes, file_sha256))
}

pub fn extract_file_blocks_from_bytes(
    rel_path: &str,
    raw_bytes: &[u8],
    file_sha256: String,
) -> FileBlocksReport {
    let content = match std::str::from_utf8(raw_bytes) {
        Ok(s) => s,
        Err(_) => {
            let msg = format!("Archivo binario o no-UTF8 omitido: {}", rel_path);
            return FileBlocksReport {
                analyzer: "binary_skip_v1".to_string(),
                file_path: rel_path.to_string(),
                file_sha256,
                total_lines: 0,
                reference_extraction_status: "not_supported_for_references".to_string(),
                blocks: vec![],
                static_references: vec![],
                unresolved_items: vec![UnresolvedItem {
                    category: "parser_unparsed".to_string(),
                    detail: msg.clone(),
                    line_start: 0,
                    line_end: 0,
                }],
                coverage: None,
                unresolved: vec![msg],
            };
        }
    };

    let lines: Vec<&str> = content.lines().collect();
    let total_lines = lines.len();

    if let Some(adapter) = select_ast_adapter(rel_path) {
        if let Ok(tree) = adapter.parse(content, rel_path) {
            let units = adapter.extract_units(&tree, content, rel_path, &file_sha256);
            let (static_refs, mut unresolved_items) =
                adapter.extract_references(&tree, content, rel_path, &units);
            let coverage = adapter.report_coverage(&tree, &units, &mut unresolved_items);
            let unresolved: Vec<String> = unresolved_items
                .iter()
                .map(|u| format!("[{}] L{}: {}", u.category, u.line_start, u.detail))
                .collect();
            let mut blocks: Vec<ExtractedBlock> = units
                .into_iter()
                .map(|u| ExtractedBlock {
                    symbol: u.symbol,
                    symbol_identity: u.symbol_identity,
                    kind: u.kind,
                    node_type: u.node_type,
                    parent_symbol: u.parent_symbol,
                    visibility: u.visibility,
                    line_start: u.line_start,
                    line_end: u.line_end,
                    byte_start: u.byte_start,
                    byte_end: u.byte_end,
                    block_sha256: u.block_sha256,
                    signature: u.signature,
                })
                .collect();

            if blocks.is_empty()
                && lines
                    .iter()
                    .any(|l| !l.trim().is_empty() && !l.trim().starts_with("//"))
            {
                let mut boot = make_block(&lines, "module_bootstrap", "module_bootstrap", 1, lines.len());
                boot.symbol_identity = format!("{}::module_bootstrap#module_bootstrap", rel_path);
                blocks.push(boot);
            }

            let ref_status =
                derive_reference_extraction_status(Some(&coverage), &static_refs, &unresolved_items);

            return FileBlocksReport {
                analyzer: coverage.metadata.analyzer_id.clone(),
                file_path: rel_path.to_string(),
                file_sha256,
                total_lines,
                reference_extraction_status: ref_status,
                blocks,
                static_references: static_refs,
                unresolved_items,
                coverage: Some(coverage),
                unresolved,
            };
        }
    }

    // Fallback to block_extractor_v1 for .svelte, .py, or unadapted extensions
    let ext = Path::new(rel_path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();

    let mut unresolved = Vec::new();
    let mut blocks = match ext.as_str() {
        "svelte" => {
            let b = extract_svelte_blocks(&lines, &mut unresolved);
            unresolved.push(
                "Extractor heurístico block_extractor_v1 para .svelte: no soporta extracción de referencias estáticas (<script>/template).".to_string(),
            );
            b
        }
        "ts" | "tsx" | "js" | "jsx" | "mts" | "cts" | "rs" | "go" => {
            extract_brace_blocks(&lines, &ext, &mut unresolved)
        }
        "py" => extract_python_blocks(&lines),
        _ => {
            unresolved.push(format!(
                "Sin extractor sintáctico específico para '.{}'; se reporta el archivo como unidad única.",
                ext
            ));
            if lines.is_empty() {
                vec![]
            } else {
                vec![make_block(&lines, "file_unit", "module", 1, lines.len())]
            }
        }
    };

    for b in &mut blocks {
        b.symbol_identity = format!("{}::{}#{}", rel_path, b.symbol, b.kind);
    }

    let unresolved_items: Vec<UnresolvedItem> = unresolved
        .iter()
        .map(|msg| UnresolvedItem {
            category: "unsupported_construct".to_string(),
            detail: msg.clone(),
            line_start: 1,
            line_end: total_lines,
        })
        .collect();

    FileBlocksReport {
        analyzer: "block_extractor_v1".to_string(),
        file_path: rel_path.to_string(),
        file_sha256,
        total_lines,
        reference_extraction_status: "not_supported_for_references".to_string(),
        blocks,
        static_references: vec![],
        unresolved_items,
        coverage: None,
        unresolved,
    }
}

fn make_block(lines: &[&str], symbol: &str, kind: &str, start: usize, end: usize) -> ExtractedBlock {
    let s = start.saturating_sub(1).min(lines.len());
    let e = end.min(lines.len());
    let slice = lines[s..e].join("\n");
    let sig = lines.get(s).copied().unwrap_or("").trim().to_string();
    ExtractedBlock {
        symbol: symbol.to_string(),
        symbol_identity: format!("{}#{}", symbol, kind),
        kind: kind.to_string(),
        node_type: kind.to_string(),
        parent_symbol: None,
        visibility: None,
        line_start: start,
        line_end: end,
        byte_start: 0,
        byte_end: slice.len(),
        block_sha256: sha256_bytes(slice.as_bytes()),
        signature: sig,
    }
}

fn brace_delta(line: &str, in_block_comment: &mut bool) -> i32 {
    let mut delta = 0i32;
    let mut in_single = false;
    let mut in_double = false;
    let mut in_backtick = false;
    let mut prev = '\0';
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if *in_block_comment {
            if c == '*' && i + 1 < chars.len() && chars[i + 1] == '/' {
                *in_block_comment = false;
                i += 2;
                prev = '/';
                continue;
            }
            prev = c;
            i += 1;
            continue;
        }
        if !in_single && !in_double && !in_backtick && c == '/' && i + 1 < chars.len() {
            if chars[i + 1] == '/' {
                break;
            }
            if chars[i + 1] == '*' {
                *in_block_comment = true;
                i += 2;
                prev = '*';
                continue;
            }
        }
        if c == '\'' && !in_double && !in_backtick && prev != '\\' {
            in_single = !in_single;
        } else if c == '"' && !in_single && !in_backtick && prev != '\\' {
            in_double = !in_double;
        } else if c == '`' && !in_single && !in_double && prev != '\\' {
            in_backtick = !in_backtick;
        } else if !in_single && !in_double && !in_backtick {
            if c == '{' {
                delta += 1;
            } else if c == '}' {
                delta -= 1;
            }
        }
        prev = c;
        i += 1;
    }
    delta
}

fn extract_ident_after(s: &str, prefix: &str) -> Option<String> {
    let rest = s.strip_prefix(prefix)?.trim_start();
    let ident: String = rest
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '$')
        .collect();
    if ident.is_empty() {
        None
    } else {
        Some(ident)
    }
}

fn extract_quoted_label(s: &str) -> Option<String> {
    for quote in ['\'', '"', '`'] {
        if let Some(start) = s.find(quote) {
            let rest = &s[start + 1..];
            if let Some(end) = rest.find(quote) {
                let label = rest[..end].trim();
                if !label.is_empty() {
                    return Some(label.to_string());
                }
            }
        }
    }
    None
}

fn detect_ts_or_rust_header(trimmed: &str, ext: &str, depth: i32, current_class: Option<&str>) -> Option<(String, String)> {
    if trimmed.is_empty() || trimmed.starts_with("//") || trimmed.starts_with("/*") || trimmed.starts_with('*') {
        return None;
    }

    if ext == "rs" {
        if depth == 0 {
            for (pat, kind) in [
                ("pub(crate) async fn ", "function"),
                ("pub(super) async fn ", "function"),
                ("pub(crate) fn ", "function"),
                ("pub(super) fn ", "function"),
                ("pub unsafe fn ", "function"),
                ("unsafe fn ", "function"),
                ("pub async fn ", "function"),
                ("async fn ", "function"),
                ("pub fn ", "function"),
                ("fn ", "function"),
                ("pub(crate) struct ", "struct"),
                ("pub struct ", "struct"),
                ("struct ", "struct"),
                ("pub(crate) enum ", "enum"),
                ("pub enum ", "enum"),
                ("enum ", "enum"),
                ("impl ", "impl"),
            ] {
                if let Some(id) = extract_ident_after(trimmed, pat) {
                    return Some((id, kind.to_string()));
                }
            }
        }
        return None;
    }

    // Logical test suite units (Vitest/Jest/Mocha) at depth 0 or inside describe()
    if depth <= 1 {
        for pat in ["it(", "it.only(", "it.skip(", "test(", "test.only(", "test.skip("] {
            if trimmed.starts_with(pat) && trimmed.contains('{') {
                let label = extract_quoted_label(trimmed).unwrap_or_else(|| "test_case".into());
                return Some((format!("test: {}", label), "test_case".to_string()));
            }
        }
    }

    // TypeScript / JavaScript / Go
    if depth == 0 {
        for (pat, kind) in [
            ("export async function ", "function"),
            ("export function ", "function"),
            ("async function ", "function"),
            ("function ", "function"),
            ("export class ", "class"),
            ("class ", "class"),
            ("export interface ", "interface"),
            ("interface ", "interface"),
            ("export type ", "type"),
            ("type ", "type"),
            ("func ", "function"),
        ] {
            if let Some(id) = extract_ident_after(trimmed, pat) {
                return Some((id, kind.to_string()));
            }
        }
        if trimmed.starts_with("const server = http.createServer") || trimmed.starts_with("export const ") || trimmed.starts_with("const ") {
            if trimmed.contains("=>") || trimmed.contains("createServer") {
                let prefix = if trimmed.starts_with("export const ") { "export const " } else { "const " };
                if let Some(id) = extract_ident_after(trimmed, prefix) {
                    return Some((id, "function_or_handler".to_string()));
                }
            }
        }
    } else if depth == 1 {
        if let Some(cls) = current_class {
            // Class method like: createTable(input: ...): TableDef {
            let clean = trimmed
                .strip_prefix("private ")
                .or_else(|| trimmed.strip_prefix("public "))
                .or_else(|| trimmed.strip_prefix("protected "))
                .unwrap_or(trimmed);
            let clean = clean.strip_prefix("async ").unwrap_or(clean);
            if clean.contains('(') && trimmed.ends_with('{') && !clean.starts_with("if") && !clean.starts_with("for") && !clean.starts_with("while") && !clean.starts_with("switch") {
                let method_name: String = clean
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_')
                    .collect();
                if !method_name.is_empty() {
                    return Some((format!("{}.{}", cls, method_name), "method".to_string()));
                }
            }
        }
    }

    None
}

fn extract_brace_blocks(lines: &[&str], ext: &str, unresolved: &mut Vec<String>) -> Vec<ExtractedBlock> {
    let mut blocks = Vec::new();
    let mut depth = 0i32;
    let mut in_block_comment = false;
    let mut current_class: Option<(String, i32)> = None;
    let mut active_block: Option<(String, String, usize, i32)> = None;

    for (idx, line) in lines.iter().enumerate() {
        let line_no = idx + 1;
        let trimmed = line.trim();
        let was_in_comment = in_block_comment;
        let delta = brace_delta(line, &mut in_block_comment);

        if active_block.is_none() && !was_in_comment {
            let cls_name = current_class.as_ref().map(|(n, _)| n.as_str());
            if let Some((sym, kind)) = detect_ts_or_rust_header(trimmed, ext, depth, cls_name) {
                if kind == "class" || kind == "impl" {
                    current_class = Some((sym.clone(), depth));
                    if !trimmed.contains('{') || delta == 0 {
                        blocks.push(make_block(lines, &sym, &kind, line_no, line_no));
                    }
                } else if trimmed.contains('{') && delta == 0 && trimmed.contains('}') {
                    blocks.push(make_block(lines, &sym, &kind, line_no, line_no));
                } else if trimmed.contains('{') {
                    active_block = Some((sym, kind, line_no, depth));
                } else {
                    blocks.push(make_block(lines, &sym, &kind, line_no, line_no));
                }
            }
        }

        depth += delta;

        if let Some((ref sym, ref kind, start_line, start_depth)) = active_block {
            if depth <= start_depth {
                blocks.push(make_block(lines, sym, kind, start_line, line_no));
                active_block = None;
            }
        }

        if let Some((_, cls_depth)) = &current_class {
            if depth <= *cls_depth {
                current_class = None;
            }
        }
    }

    if let Some((sym, kind, start_line, _)) = active_block {
        unresolved.push(format!("Bloque '{}' ({}) no cerró llaves antes de EOF.", sym, kind));
        blocks.push(make_block(lines, &sym, &kind, start_line, lines.len()));
    }

    // Fallback for imperative bootstrap modules (e.g. main.ts calling mount())
    if blocks.is_empty() && lines.iter().any(|l| !l.trim().is_empty() && !l.trim().starts_with("//")) {
        blocks.push(make_block(lines, "module_bootstrap", "module_bootstrap", 1, lines.len()));
    }

    blocks
}

fn extract_svelte_blocks(lines: &[&str], unresolved: &mut Vec<String>) -> Vec<ExtractedBlock> {
    let mut blocks = Vec::new();
    let mut script_start = None;
    let mut script_end = None;
    let mut style_start = None;
    let mut style_end = None;

    for (idx, line) in lines.iter().enumerate() {
        let t = line.trim();
        let ln = idx + 1;
        if t.starts_with("<script") && script_start.is_none() {
            script_start = Some(ln);
        } else if t.starts_with("</script>") && script_start.is_some() && script_end.is_none() {
            script_end = Some(ln);
        } else if t.starts_with("<style") && style_start.is_none() {
            style_start = Some(ln);
        } else if t.starts_with("</style>") && style_start.is_some() && style_end.is_none() {
            style_end = Some(ln);
        }
    }

    if let (Some(ss), Some(se)) = (script_start, script_end) {
        if se > ss + 1 {
            let inner = &lines[ss..se - 1];
            let mut inner_blocks = extract_brace_blocks(inner, "ts", unresolved);
            if inner_blocks.is_empty() {
                blocks.push(make_block(lines, "script_state", "script_block", ss, se));
            } else {
                for b in &mut inner_blocks {
                    b.line_start += ss;
                    b.line_end += ss;
                }
                blocks.extend(inner_blocks);
            }
        }
    }

    let tpl_start = script_end.map(|e| e + 1).unwrap_or(1);
    let tpl_end = style_start.map(|s| s.saturating_sub(1)).unwrap_or(lines.len());
    if tpl_start <= tpl_end && tpl_start <= lines.len() {
        let has_content = lines[tpl_start - 1..tpl_end.min(lines.len())]
            .iter()
            .any(|l| !l.trim().is_empty());
        if has_content {
            blocks.push(make_block(
                lines,
                "svelte_template",
                "template_block",
                tpl_start,
                tpl_end.min(lines.len()),
            ));
        }
    }

    if let (Some(sts), Some(ste)) = (style_start, style_end) {
        blocks.push(make_block(lines, "svelte_style", "style_block", sts, ste));
    }

    blocks
}

fn extract_python_blocks(lines: &[&str]) -> Vec<ExtractedBlock> {
    let mut blocks = Vec::new();
    let mut starts: Vec<(String, String, usize)> = Vec::new();
    for (idx, line) in lines.iter().enumerate() {
        let t = line.trim_start();
        if line.len() == t.len() {
            for (pat, kind) in [("async def ", "function"), ("def ", "function"), ("class ", "class")] {
                if let Some(id) = extract_ident_after(t, pat) {
                    starts.push((id, kind.to_string(), idx + 1));
                }
            }
        }
    }
    for i in 0..starts.len() {
        let (sym, kind, start) = &starts[i];
        let end = if i + 1 < starts.len() {
            starts[i + 1].2 - 1
        } else {
            lines.len()
        };
        blocks.push(make_block(lines, sym, kind, *start, end));
    }
    blocks
}

const AST_MEM_CACHE_MAX_ENTRIES: usize = 2048;
const AST_MEM_CACHE_MAX_BYTES: usize = 32 * 1024 * 1024;

struct CacheEntry {
    sha: String,
    report: FileBlocksReport,
    approx_bytes: usize,
    last_tick: u64,
}

struct AstMemCache {
    entries: HashMap<(String, String), CacheEntry>,
    lru_order: VecDeque<((String, String), u64)>,
    total_bytes: usize,
    tick: u64,
}

impl AstMemCache {
    fn new() -> Self {
        Self {
            entries: HashMap::new(),
            lru_order: VecDeque::new(),
            total_bytes: 0,
            tick: 0,
        }
    }

    fn remove_key(&mut self, key: &(String, String)) {
        if let Some(old) = self.entries.remove(key) {
            self.total_bytes = self.total_bytes.saturating_sub(old.approx_bytes);
        }
    }

    fn compact_lru_if_needed(&mut self) {
        let limit = self.entries.len().saturating_mul(2).max(64);
        if self.lru_order.len() <= limit {
            return;
        }
        let mut live: Vec<((String, String), u64)> = self
            .entries
            .iter()
            .map(|(k, v)| (k.clone(), v.last_tick))
            .collect();
        live.sort_by_key(|(_, t)| *t);
        self.lru_order = live.into_iter().collect();
    }

    fn get_if_fresh(&mut self, key: &(String, String), sha: &str) -> Option<FileBlocksReport> {
        let is_match = self.entries.get(key).is_some_and(|e| e.sha == sha);
        if !is_match {
            return None;
        }
        self.tick = self.tick.wrapping_add(1);
        let t = self.tick;
        let rep = {
            let entry = self.entries.get_mut(key)?;
            entry.last_tick = t;
            entry.report.clone()
        };
        self.lru_order.push_back((key.clone(), t));
        self.compact_lru_if_needed();
        Some(rep)
    }

    fn insert_bounded(
        &mut self,
        key: (String, String),
        sha: String,
        report: FileBlocksReport,
        approx_bytes: usize,
        max_entries: usize,
        max_bytes: usize,
    ) {
        if approx_bytes > max_bytes || max_entries == 0 {
            self.remove_key(&key);
            return;
        }
        self.remove_key(&key);
        self.tick = self.tick.wrapping_add(1);
        let t = self.tick;
        self.total_bytes = self.total_bytes.saturating_add(approx_bytes);
        self.entries.insert(
            key.clone(),
            CacheEntry {
                sha,
                report,
                approx_bytes,
                last_tick: t,
            },
        );
        self.lru_order.push_back((key, t));

        while self.entries.len() > max_entries || self.total_bytes > max_bytes {
            let Some((old_k, old_t)) = self.lru_order.pop_front() else {
                break;
            };
            if self.entries.get(&old_k).is_some_and(|e| e.last_tick == old_t) {
                self.remove_key(&old_k);
            }
        }
        self.compact_lru_if_needed();
    }
}

fn estimate_report_bytes(rep: &FileBlocksReport) -> usize {
    let mut bytes = std::mem::size_of::<FileBlocksReport>()
        + rep.analyzer.capacity()
        + rep.file_path.capacity()
        + rep.file_sha256.capacity()
        + rep.reference_extraction_status.capacity();
    for b in &rep.blocks {
        bytes += std::mem::size_of::<ExtractedBlock>()
            + b.symbol.capacity()
            + b.symbol_identity.capacity()
            + b.kind.capacity()
            + b.node_type.capacity()
            + b.parent_symbol.as_ref().map_or(0, |s| s.capacity())
            + b.visibility.as_ref().map_or(0, |s| s.capacity())
            + b.block_sha256.capacity()
            + b.signature.capacity();
    }
    for sr in &rep.static_references {
        bytes += std::mem::size_of::<StaticReference>()
            + sr.from_ref.capacity()
            + sr.to_ref.capacity()
            + sr.epistemic_origin.capacity()
            + sr.semantic_type.capacity()
            + sr.resolution_status.capacity()
            + sr.target_identity.as_ref().map_or(0, |s| s.capacity());
        for ib in &sr.import_bindings {
            bytes += std::mem::size_of::<crate::ast::ImportBinding>()
                + ib.imported_name.capacity()
                + ib.local_alias.capacity();
        }
    }
    for u in &rep.unresolved_items {
        bytes += std::mem::size_of::<UnresolvedItem>()
            + u.category.capacity()
            + u.detail.capacity();
    }
    for s in &rep.unresolved {
        bytes += std::mem::size_of::<String>() + s.capacity();
    }
    bytes
}

fn ast_mem_cache() -> &'static Mutex<AstMemCache> {
    static CACHE: OnceLock<Mutex<AstMemCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(AstMemCache::new()))
}

fn ast_cache_key(repo_root: &Path, rel_path: &str) -> (String, String) {
    let canonical_repo = fs::canonicalize(repo_root)
        .unwrap_or_else(|_| repo_root.to_path_buf())
        .to_string_lossy()
        .to_string();
    let normalized_rel = rel_path.replace('\\', "/");
    let normalized_rel = normalized_rel.trim_start_matches("./").to_string();
    (canonical_repo, normalized_rel)
}

pub fn extract_file_blocks_cached(
    repo_root: &Path,
    rel_path: &str,
) -> Result<FileBlocksReport, String> {
    let key = ast_cache_key(repo_root, rel_path);

    let full = match crate::git_util::resolve_safe_read_path(repo_root, rel_path) {
        Ok(p) => p,
        Err(e) => {
            if let Ok(mut guard) = ast_mem_cache().lock() {
                guard.remove_key(&key);
            }
            return Err(e);
        }
    };

    let bytes = match fs::read(&full) {
        Ok(b) => b,
        Err(e) => {
            if let Ok(mut guard) = ast_mem_cache().lock() {
                guard.remove_key(&key);
            }
            return Err(format!("Failed to read {}: {}", rel_path, e));
        }
    };
    let sha = sha256_bytes(&bytes);

    if let Ok(mut guard) = ast_mem_cache().lock() {
        if let Some(rep) = guard.get_if_fresh(&key, &sha) {
            return Ok(rep);
        }
    }

    let rep = extract_file_blocks_from_bytes(rel_path, &bytes, sha.clone());
    let approx_bytes = estimate_report_bytes(&rep);
    if let Ok(mut guard) = ast_mem_cache().lock() {
        guard.insert_bounded(
            key,
            sha,
            rep.clone(),
            approx_bytes,
            AST_MEM_CACHE_MAX_ENTRIES,
            AST_MEM_CACHE_MAX_BYTES,
        );
    }
    Ok(rep)
}

#[cfg(test)]
mod ast_cache_tests {
    use super::*;

    fn dummy_report(path: &str, bytes: &[u8]) -> FileBlocksReport {
        let sha = sha256_bytes(bytes);
        extract_file_blocks_from_bytes(path, bytes, sha)
    }

    #[test]
    fn lru_order_stays_bounded_under_repeated_hits() {
        let mut cache = AstMemCache::new();
        for i in 0..10 {
            let path = format!("src/f{}.ts", i);
            let src = format!("export function fn{}() {{ return {}; }}", i, i);
            let rep = dummy_report(&path, src.as_bytes());
            let approx = estimate_report_bytes(&rep);
            cache.insert_bounded(
                ("/tmp/repo_lru".to_string(), path),
                rep.file_sha256.clone(),
                rep,
                approx,
                2048,
                32 * 1024 * 1024,
            );
        }
        assert_eq!(cache.entries.len(), 10);

        for round in 0..2000 {
            let idx = round % 10;
            let path = format!("src/f{}.ts", idx);
            let src = format!("export function fn{}() {{ return {}; }}", idx, idx);
            let sha = sha256_bytes(src.as_bytes());
            let hit = cache.get_if_fresh(&("/tmp/repo_lru".to_string(), path), &sha);
            assert!(hit.is_some());
        }

        assert_eq!(cache.entries.len(), 10);
        assert!(
            cache.lru_order.len() <= 64,
            "lru_order must compact and stay bounded, got {}",
            cache.lru_order.len()
        );
    }

    #[test]
    fn byte_budget_evicts_lru_entries() {
        let mut cache = AstMemCache::new();
        let rep0 = dummy_report("src/f0.ts", b"export function f0() { return 0; }");
        let sz0 = estimate_report_bytes(&rep0);
        let rep1 = dummy_report("src/f1.ts", b"export function f1() { return 1; }");
        let sz1 = estimate_report_bytes(&rep1);
        let rep2 = dummy_report("src/f2.ts", b"export function f2() { return 2; }");
        let sz2 = estimate_report_bytes(&rep2);

        let budget = sz0 + sz1;
        cache.insert_bounded(
            ("/tmp/repo_bytes".to_string(), "src/f0.ts".to_string()),
            rep0.file_sha256.clone(),
            rep0.clone(),
            sz0,
            100,
            budget,
        );
        cache.insert_bounded(
            ("/tmp/repo_bytes".to_string(), "src/f1.ts".to_string()),
            rep1.file_sha256.clone(),
            rep1.clone(),
            sz1,
            100,
            budget,
        );
        assert!(cache
            .get_if_fresh(
                &("/tmp/repo_bytes".to_string(), "src/f0.ts".to_string()),
                &rep0.file_sha256
            )
            .is_some());

        cache.insert_bounded(
            ("/tmp/repo_bytes".to_string(), "src/f2.ts".to_string()),
            rep2.file_sha256.clone(),
            rep2,
            sz2,
            100,
            budget,
        );

        assert!(cache.total_bytes <= budget);
        assert!(cache
            .entries
            .contains_key(&("/tmp/repo_bytes".to_string(), "src/f0.ts".to_string())));
        assert!(!cache
            .entries
            .contains_key(&("/tmp/repo_bytes".to_string(), "src/f1.ts".to_string())));
        assert!(cache
            .entries
            .contains_key(&("/tmp/repo_bytes".to_string(), "src/f2.ts".to_string())));
    }

    #[test]
    fn single_read_hash_matches_parsed_bytes_and_invalidates_on_change() {
        let dir = tempfile::TempDir::new().unwrap();
        let src_dir = dir.path().join("src");
        fs::create_dir_all(&src_dir).unwrap();
        let file = src_dir.join("mod.ts");

        let v1 = b"export function v1(): number { return 1; }\n";
        fs::write(&file, v1).unwrap();
        let rep1 = extract_file_blocks_cached(dir.path(), "src/mod.ts").unwrap();
        assert_eq!(rep1.file_sha256, sha256_bytes(v1));
        assert_eq!(rep1.blocks[0].symbol, "v1");

        let v2 = b"export function v2(): number { return 2; }\n";
        fs::write(&file, v2).unwrap();
        let rep2 = extract_file_blocks_cached(dir.path(), "src/mod.ts").unwrap();
        assert_eq!(rep2.file_sha256, sha256_bytes(v2));
        assert_eq!(rep2.blocks[0].symbol, "v2");
    }

    #[test]
    fn cached_report_matches_uncached_across_rust_ts_and_svelte() {
        let dir = tempfile::TempDir::new().unwrap();
        fs::create_dir_all(dir.path().join("src")).unwrap();
        fs::write(
            dir.path().join("src/lib.rs"),
            "use std::fmt;\npub fn greet() -> i32 { 42 }\n",
        )
        .unwrap();
        fs::write(
            dir.path().join("src/app.ts"),
            "import { x } from './other';\nexport class Svc { run() { return x; } }\n",
        )
        .unwrap();
        fs::write(
            dir.path().join("src/App.svelte"),
            "<script>\nlet count = 0;\n</script>\n<button>{count}</button>\n",
        )
        .unwrap();

        for rel in ["src/lib.rs", "src/app.ts", "src/App.svelte"] {
            let uncached = extract_file_blocks(dir.path(), rel).unwrap();
            let cold = extract_file_blocks_cached(dir.path(), rel).unwrap();
            let warm = extract_file_blocks_cached(dir.path(), rel).unwrap();

            let j_uncached = serde_json::to_value(&uncached).unwrap();
            let j_cold = serde_json::to_value(&cold).unwrap();
            let j_warm = serde_json::to_value(&warm).unwrap();
            assert_eq!(j_cold, j_uncached, "cold cache mismatch for {}", rel);
            assert_eq!(j_warm, j_uncached, "warm cache mismatch for {}", rel);
        }
    }

    #[test]
    fn cache_invalidates_on_delete_recreate_and_rejects_traversal() {
        let dir = tempfile::TempDir::new().unwrap();
        fs::create_dir_all(dir.path().join("src")).unwrap();
        let f = dir.path().join("src/ephemeral.ts");

        fs::write(&f, b"export function first() {}\n").unwrap();
        let r1 = extract_file_blocks_cached(dir.path(), "src/ephemeral.ts").unwrap();
        assert_eq!(r1.blocks[0].symbol, "first");

        fs::remove_file(&f).unwrap();
        assert!(extract_file_blocks_cached(dir.path(), "src/ephemeral.ts").is_err());

        fs::write(&f, b"export function recreated() {}\n").unwrap();
        let r2 = extract_file_blocks_cached(dir.path(), "src/ephemeral.ts").unwrap();
        assert_eq!(r2.blocks[0].symbol, "recreated");
        assert_ne!(r1.file_sha256, r2.file_sha256);

        assert!(extract_file_blocks_cached(dir.path(), "../outside.ts").is_err());
    }

    #[test]
    fn cache_is_thread_safe_under_concurrent_reads_and_updates() {
        let dir = tempfile::TempDir::new().unwrap();
        fs::create_dir_all(dir.path().join("src")).unwrap();
        let f = dir.path().join("src/shared.ts");
        let initial = b"export function alpha() { return 1; }\n";
        fs::write(&f, initial).unwrap();

        let mut valid_versions: Vec<(String, String)> =
            vec![(sha256_bytes(initial), "alpha".to_string())];
        for iter in (0..25).step_by(5) {
            let body = format!("export function v{}() {{ return {}; }}\n", iter, iter);
            valid_versions.push((sha256_bytes(body.as_bytes()), format!("v{}", iter)));
        }

        std::thread::scope(|s| {
            for t in 0..6 {
                let root = dir.path();
                let expected = &valid_versions;
                s.spawn(move || {
                    for iter in 0..25 {
                        if t == 0 && iter % 5 == 0 {
                            let body =
                                format!("export function v{}() {{ return {}; }}\n", iter, iter);
                            let tmp_f = root.join("src/shared.ts.tmp");
                            if fs::write(&tmp_f, body.as_bytes()).is_ok() {
                                let _ = fs::rename(&tmp_f, root.join("src/shared.ts"));
                            }
                        }
                        if let Ok(rep) = extract_file_blocks_cached(root, "src/shared.ts") {
                            assert_eq!(rep.blocks.len(), 1);
                            let sym = &rep.blocks[0].symbol;
                            assert!(
                                expected.iter().any(|(sha, s)| sha == &rep.file_sha256 && s == sym),
                                "inconsistent concurrent report: sha={}, symbol={}",
                                rep.file_sha256,
                                sym
                            );
                        }
                    }
                });
            }
        });
    }
}
