use crate::git_util::sha256_bytes;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use tree_sitter::{Language, Node, Parser, Tree};

#[derive(Debug, Clone, Serialize)]
pub struct AstAdapterMetadata {
    pub analyzer_id: String,
    pub language: String,
    pub extensions: Vec<String>,
    pub grammar_version: String,
    pub supported_nodes: Vec<String>,
    pub resolvable_refs: Vec<String>,
    pub known_limitations: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct UnresolvedItem {
    pub category: String,
    pub detail: String,
    pub line_start: usize,
    pub line_end: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct ImportBinding {
    pub imported_name: String,
    pub local_alias: String,
    pub is_namespace: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct StaticReference {
    pub from_ref: String,
    pub to_ref: String,
    pub epistemic_origin: String,
    pub semantic_type: String,
    pub resolution_status: String,
    pub target_identity: Option<String>,
    pub line: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub import_bindings: Vec<ImportBinding>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CoverageReport {
    pub parsed_ok: bool,
    pub syntax_error_nodes: usize,
    pub blocks_extracted: usize,
    pub fallback_used: bool,
    pub metadata: AstAdapterMetadata,
}

#[derive(Debug, Clone, Serialize)]
pub struct NormalizedUnit {
    pub symbol: String,
    pub symbol_identity: String,
    pub kind: String,
    pub node_type: String,
    pub parent_symbol: Option<String>,
    pub visibility: Option<String>,
    pub signature: String,
    pub line_start: usize,
    pub line_end: usize,
    pub byte_start: usize,
    pub byte_end: usize,
    pub block_sha256: String,
    pub file_sha256: String,
    pub analyzer_id: String,
}

pub trait AstAdapter {
    fn metadata(&self) -> AstAdapterMetadata;
    fn supports(&self, rel_path: &str) -> bool;
    fn language_for(&self, rel_path: &str) -> Language;

    fn parse(&self, source: &str, rel_path: &str) -> Result<Tree, String> {
        let mut parser = Parser::new();
        parser
            .set_language(&self.language_for(rel_path))
            .map_err(|e| format!("Failed to set language for {}: {}", rel_path, e))?;
        parser
            .parse(source, None)
            .ok_or_else(|| format!("Tree-sitter returned None for {}", rel_path))
    }

    fn extract_units(
        &self,
        tree: &Tree,
        source: &str,
        rel_path: &str,
        file_sha256: &str,
    ) -> Vec<NormalizedUnit>;

    fn extract_references(
        &self,
        tree: &Tree,
        source: &str,
        rel_path: &str,
        units: &[NormalizedUnit],
    ) -> (Vec<StaticReference>, Vec<UnresolvedItem>);

    fn report_coverage(
        &self,
        tree: &Tree,
        units: &[NormalizedUnit],
        unresolved: &mut Vec<UnresolvedItem>,
    ) -> CoverageReport {
        let mut syntax_errors = 0usize;
        collect_syntax_errors(tree.root_node(), unresolved, &mut syntax_errors);
        CoverageReport {
            parsed_ok: syntax_errors == 0,
            syntax_error_nodes: syntax_errors,
            blocks_extracted: units.len(),
            fallback_used: false,
            metadata: self.metadata(),
        }
    }
}

fn collect_syntax_errors(node: Node, unresolved: &mut Vec<UnresolvedItem>, count: &mut usize) {
    if node.is_error() || node.is_missing() {
        *count += 1;
        if *count <= 20 {
            unresolved.push(UnresolvedItem {
                category: "syntax_error".to_string(),
                detail: format!("Nodo sintáctico {} en árbol AST", node.kind()),
                line_start: node.start_position().row + 1,
                line_end: node.end_position().row + 1,
            });
        }
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        collect_syntax_errors(child, unresolved, count);
    }
}

fn node_text<'a>(node: Node, source: &'a str) -> &'a str {
    &source[node.byte_range()]
}

fn first_line(text: &str) -> String {
    text.lines().next().unwrap_or("").trim().to_string()
}

fn make_identity(
    rel_path: &str,
    parent: Option<&str>,
    symbol: &str,
    kind: &str,
    seen: &mut HashMap<String, usize>,
) -> String {
    let base = match parent {
        Some(p) if !p.is_empty() && !symbol.starts_with(&format!("{}.", p)) => {
            format!("{}::{}::{}#{}", rel_path, p, symbol, kind)
        }
        _ => format!("{}::{}#{}", rel_path, symbol, kind),
    };
    let count = seen.entry(base.clone()).or_insert(0);
    *count += 1;
    if *count == 1 {
        base
    } else {
        format!("{}@{}", base, count)
    }
}

fn build_unit(
    node: Node,
    source: &str,
    rel_path: &str,
    file_sha256: &str,
    analyzer_id: &str,
    symbol: String,
    kind: &str,
    parent_symbol: Option<String>,
    visibility: Option<String>,
    seen: &mut HashMap<String, usize>,
) -> NormalizedUnit {
    let text = node_text(node, source);
    let identity = make_identity(
        rel_path,
        parent_symbol.as_deref(),
        &symbol,
        kind,
        seen,
    );
    NormalizedUnit {
        symbol,
        symbol_identity: identity,
        kind: kind.to_string(),
        node_type: node.kind().to_string(),
        parent_symbol,
        visibility,
        signature: first_line(text),
        line_start: node.start_position().row + 1,
        line_end: node.end_position().row + 1,
        byte_start: node.start_byte(),
        byte_end: node.end_byte(),
        block_sha256: sha256_bytes(text.as_bytes()),
        file_sha256: file_sha256.to_string(),
        analyzer_id: analyzer_id.to_string(),
    }
}

pub fn resolve_target_identity_pairs(
    callee: &str,
    pairs: &[(String, String)],
) -> (String, Option<String>) {
    let simple = callee.rsplit(&['.', ':'][..]).next().unwrap_or(callee);
    let exact_matches: Vec<&str> = pairs
        .iter()
        .filter(|(sym, _)| sym == callee)
        .map(|(_, id)| id.as_str())
        .collect();
    if exact_matches.len() == 1 {
        return ("resolved_static".to_string(), Some(exact_matches[0].to_string()));
    }
    if exact_matches.len() > 1 {
        return ("detected".to_string(), None);
    }
    let suffix_matches: Vec<&str> = pairs
        .iter()
        .filter(|(sym, _)| sym == simple || sym.ends_with(&format!(".{}", simple)))
        .map(|(_, id)| id.as_str())
        .collect();
    if suffix_matches.len() == 1 {
        return ("resolved_static".to_string(), Some(suffix_matches[0].to_string()));
    }
    ("detected".to_string(), None)
}

fn resolve_target_identity(
    callee: &str,
    units: &[NormalizedUnit],
) -> (String, Option<String>) {
    let simple = callee.rsplit(&['.', ':'][..]).next().unwrap_or(callee);
    let exact_matches: Vec<&NormalizedUnit> = units
        .iter()
        .filter(|u| u.symbol == callee)
        .collect();
    if exact_matches.len() == 1 {
        return ("resolved_static".to_string(), Some(exact_matches[0].symbol_identity.clone()));
    }
    if exact_matches.len() > 1 {
        return ("detected".to_string(), None);
    }
    let suffix_matches: Vec<&NormalizedUnit> = units
        .iter()
        .filter(|u| u.symbol == simple || u.symbol.ends_with(&format!(".{}", simple)))
        .collect();
    if suffix_matches.len() == 1 {
        return ("resolved_static".to_string(), Some(suffix_matches[0].symbol_identity.clone()));
    }
    ("detected".to_string(), None)
}

fn enclosing_identity(node: Node, units: &[NormalizedUnit], rel_path: &str) -> String {
    let sb = node.start_byte();
    units
        .iter()
        .filter(|u| sb >= u.byte_start && sb <= u.byte_end)
        .min_by_key(|u| u.byte_end - u.byte_start)
        .map(|u| u.symbol_identity.clone())
        .unwrap_or_else(|| rel_path.to_string())
}

// ============================================================================
// 1. Rust AST Adapter (tree-sitter-rust)
// ============================================================================

pub struct RustAstAdapter;

impl AstAdapter for RustAstAdapter {
    fn metadata(&self) -> AstAdapterMetadata {
        AstAdapterMetadata {
            analyzer_id: "treesitter_rust_v1".into(),
            language: "rust".into(),
            extensions: vec![".rs".into()],
            grammar_version: "0.23".into(),
            supported_nodes: vec![
                "function_item".into(),
                "struct_item".into(),
                "enum_item".into(),
                "trait_item".into(),
                "impl_item".into(),
                "type_item".into(),
            ],
            resolvable_refs: vec!["calls".into(), "imports".into()],
            known_limitations: vec![
                "No expande macros declarativas ni procedurales (macro_invocation)".into(),
                "La resolución entre módulos/crates externos queda en estado detected".into(),
            ],
        }
    }

    fn supports(&self, rel_path: &str) -> bool {
        Path::new(rel_path)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("rs"))
            .unwrap_or(false)
    }

    fn language_for(&self, _rel_path: &str) -> Language {
        tree_sitter_rust::LANGUAGE.into()
    }

    fn extract_units(
        &self,
        tree: &Tree,
        source: &str,
        rel_path: &str,
        file_sha256: &str,
    ) -> Vec<NormalizedUnit> {
        let mut units = Vec::new();
        let mut seen = HashMap::new();
        walk_rust(tree.root_node(), source, rel_path, file_sha256, None, &mut units, &mut seen);
        units
    }

    fn extract_references(
        &self,
        tree: &Tree,
        source: &str,
        rel_path: &str,
        units: &[NormalizedUnit],
    ) -> (Vec<StaticReference>, Vec<UnresolvedItem>) {
        let mut refs = Vec::new();
        let mut unresolved = Vec::new();
        let mut dedup = HashSet::new();
        walk_rust_refs(
            tree.root_node(),
            source,
            rel_path,
            units,
            &mut refs,
            &mut unresolved,
            &mut dedup,
        );
        (refs, unresolved)
    }
}

fn rust_visibility(node: Node, source: &str) -> Option<String> {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "visibility_modifier" {
            return Some(node_text(child, source).trim().to_string());
        }
    }
    None
}

fn walk_rust(
    node: Node,
    source: &str,
    rel_path: &str,
    file_sha256: &str,
    parent_impl: Option<&str>,
    units: &mut Vec<NormalizedUnit>,
    seen: &mut HashMap<String, usize>,
) {
    match node.kind() {
        "function_item" => {
            if let Some(name_node) = node.child_by_field_name("name") {
                let fn_name = node_text(name_node, source).trim().to_string();
                let vis = rust_visibility(node, source);
                let (symbol, kind, parent) = match parent_impl {
                    Some(imp) => (format!("{}.{}", imp, fn_name), "method", Some(imp.to_string())),
                    None => (fn_name, "function", None),
                };
                units.push(build_unit(
                    node,
                    source,
                    rel_path,
                    file_sha256,
                    "treesitter_rust_v1",
                    symbol,
                    kind,
                    parent,
                    vis,
                    seen,
                ));
            }
            return;
        }
        "struct_item" | "enum_item" | "trait_item" | "type_item" => {
            if let Some(name_node) = node.child_by_field_name("name") {
                let name = node_text(name_node, source).trim().to_string();
                let kind = match node.kind() {
                    "struct_item" => "struct",
                    "enum_item" => "enum",
                    "trait_item" => "trait",
                    _ => "type_alias",
                };
                let vis = rust_visibility(node, source);
                units.push(build_unit(
                    node,
                    source,
                    rel_path,
                    file_sha256,
                    "treesitter_rust_v1",
                    name,
                    kind,
                    None,
                    vis,
                    seen,
                ));
            }
            return;
        }
        "impl_item" => {
            let type_name = node
                .child_by_field_name("type")
                .map(|n| node_text(n, source).trim().to_string())
                .unwrap_or_else(|| "impl".to_string());
            let clean_type = type_name
                .split('<')
                .next()
                .unwrap_or(&type_name)
                .trim()
                .to_string();
            let clean_impl = if let Some(trait_node) = node.child_by_field_name("trait") {
                let trait_raw = node_text(trait_node, source).trim();
                let clean_trait = trait_raw.split('<').next().unwrap_or(trait_raw).trim();
                format!("{} for {}", clean_trait, clean_type)
            } else {
                clean_type
            };
            units.push(build_unit(
                node,
                source,
                rel_path,
                file_sha256,
                "treesitter_rust_v1",
                clean_impl.clone(),
                "impl",
                None,
                None,
                seen,
            ));
            let mut cursor = node.walk();
            for child in node.children(&mut cursor) {
                walk_rust(
                    child,
                    source,
                    rel_path,
                    file_sha256,
                    Some(&clean_impl),
                    units,
                    seen,
                );
            }
            return;
        }
        _ => {}
    }

    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        walk_rust(child, source, rel_path, file_sha256, parent_impl, units, seen);
    }
}

fn walk_rust_refs(
    node: Node,
    source: &str,
    rel_path: &str,
    units: &[NormalizedUnit],
    refs: &mut Vec<StaticReference>,
    unresolved: &mut Vec<UnresolvedItem>,
    dedup: &mut HashSet<(String, String, String)>,
) {
    match node.kind() {
        "use_declaration" => {
            if let Some(arg) = node.child_by_field_name("argument") {
                let target = node_text(arg, source).trim().to_string();
                let from = enclosing_identity(node, units, rel_path);
                if dedup.insert((from.clone(), target.clone(), "imports".into())) {
                    refs.push(StaticReference {
                        from_ref: from,
                        to_ref: target,
                        epistemic_origin: "static_reference".into(),
                        semantic_type: "imports".into(),
                        resolution_status: "detected".into(),
                        target_identity: None,
                        line: node.start_position().row + 1,
                        import_bindings: Vec::new(),
                    });
                }
            }
        }
        "call_expression" => {
            if let Some(func) = node.child_by_field_name("function") {
                let target = node_text(func, source).trim().to_string();
                let from = enclosing_identity(node, units, rel_path);
                let (res_status, tid) = resolve_target_identity(&target, units);
                if dedup.insert((from.clone(), target.clone(), "calls".into())) {
                    refs.push(StaticReference {
                        from_ref: from,
                        to_ref: target,
                        epistemic_origin: "static_reference".into(),
                        semantic_type: "calls".into(),
                        resolution_status: res_status,
                        target_identity: tid,
                        line: node.start_position().row + 1,
                        import_bindings: Vec::new(),
                    });
                }
            }
        }
        "macro_invocation" => {
            if unresolved.len() < 30 {
                let mname = node
                    .child_by_field_name("macro")
                    .map(|n| node_text(n, source).trim().to_string())
                    .unwrap_or_else(|| "macro!".into());
                unresolved.push(UnresolvedItem {
                    category: "external_context_required".into(),
                    detail: format!("Invocación de macro '{}' no expandida estáticamente", mname),
                    line_start: node.start_position().row + 1,
                    line_end: node.end_position().row + 1,
                });
            }
        }
        _ => {}
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        walk_rust_refs(child, source, rel_path, units, refs, unresolved, dedup);
    }
}

// ============================================================================
// 2. TypeScript / JavaScript AST Adapter (tree-sitter-typescript & javascript)
// ============================================================================

pub struct TypeScriptAstAdapter;

impl AstAdapter for TypeScriptAstAdapter {
    fn metadata(&self) -> AstAdapterMetadata {
        AstAdapterMetadata {
            analyzer_id: "treesitter_ts_v1".into(),
            language: "typescript_javascript".into(),
            extensions: vec![
                ".ts".into(),
                ".tsx".into(),
                ".mts".into(),
                ".cts".into(),
                ".js".into(),
                ".jsx".into(),
                ".mjs".into(),
                ".cjs".into(),
            ],
            grammar_version: "0.23".into(),
            supported_nodes: vec![
                "function_declaration".into(),
                "method_definition".into(),
                "class_declaration".into(),
                "interface_declaration".into(),
                "type_alias_declaration".into(),
                "arrow_function_const".into(),
                "test_case".into(),
            ],
            resolvable_refs: vec!["calls".into(), "imports".into()],
            known_limitations: vec![
                "Despacho dinámico, reflexión y imports resueltos por path alias dependen de contexto externo".into(),
            ],
        }
    }

    fn supports(&self, rel_path: &str) -> bool {
        let ext = Path::new(rel_path)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();
        matches!(
            ext.as_str(),
            "ts" | "tsx" | "mts" | "cts" | "js" | "jsx" | "mjs" | "cjs"
        )
    }

    fn language_for(&self, rel_path: &str) -> Language {
        let ext = Path::new(rel_path)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();
        match ext.as_str() {
            "tsx" | "jsx" => tree_sitter_typescript::LANGUAGE_TSX.into(),
            "js" | "mjs" | "cjs" => tree_sitter_javascript::LANGUAGE.into(),
            _ => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
        }
    }

    fn extract_units(
        &self,
        tree: &Tree,
        source: &str,
        rel_path: &str,
        file_sha256: &str,
    ) -> Vec<NormalizedUnit> {
        let mut units = Vec::new();
        let mut seen = HashMap::new();
        walk_ts(tree.root_node(), source, rel_path, file_sha256, None, &mut units, &mut seen);
        units
    }

    fn extract_references(
        &self,
        tree: &Tree,
        source: &str,
        rel_path: &str,
        units: &[NormalizedUnit],
    ) -> (Vec<StaticReference>, Vec<UnresolvedItem>) {
        let mut refs = Vec::new();
        let mut unresolved = Vec::new();
        let mut dedup = HashSet::new();
        walk_ts_refs(
            tree.root_node(),
            source,
            rel_path,
            units,
            &mut refs,
            &mut unresolved,
            &mut dedup,
        );
        (refs, unresolved)
    }
}

fn ts_visibility(node: Node, source: &str) -> Option<String> {
    let parent = node.parent()?;
    if parent.kind() == "export_statement" {
        let mut cursor = parent.walk();
        for ch in parent.children(&mut cursor) {
            if ch.kind() == "default" {
                return Some("export_default".to_string());
            }
        }
        let raw = node_text(parent, source).trim_start();
        if raw.starts_with("export default") {
            return Some("export_default".to_string());
        }
        return Some("export".to_string());
    }
    None
}

fn walk_ts(
    node: Node,
    source: &str,
    rel_path: &str,
    file_sha256: &str,
    parent_class: Option<&str>,
    units: &mut Vec<NormalizedUnit>,
    seen: &mut HashMap<String, usize>,
) {
    match node.kind() {
        "function_declaration" => {
            if let Some(name_node) = node.child_by_field_name("name") {
                let name = node_text(name_node, source).trim().to_string();
                let vis = ts_visibility(node, source);
                units.push(build_unit(
                    node,
                    source,
                    rel_path,
                    file_sha256,
                    "treesitter_ts_v1",
                    name,
                    "function",
                    parent_class.map(|s| s.to_string()),
                    vis,
                    seen,
                ));
            }
            return;
        }
        "class_declaration" => {
            let cname = node
                .child_by_field_name("name")
                .map(|n| node_text(n, source).trim().to_string())
                .unwrap_or_else(|| "AnonymousClass".into());
            let vis = ts_visibility(node, source);
            units.push(build_unit(
                node,
                source,
                rel_path,
                file_sha256,
                "treesitter_ts_v1",
                cname.clone(),
                "class",
                None,
                vis,
                seen,
            ));
            let mut cursor = node.walk();
            for child in node.children(&mut cursor) {
                walk_ts(child, source, rel_path, file_sha256, Some(&cname), units, seen);
            }
            return;
        }
        "method_definition" => {
            if let Some(name_node) = node.child_by_field_name("name") {
                let mname = node_text(name_node, source).trim().to_string();
                let (symbol, parent) = match parent_class {
                    Some(c) => (format!("{}.{}", c, mname), Some(c.to_string())),
                    None => (mname, None),
                };
                units.push(build_unit(
                    node,
                    source,
                    rel_path,
                    file_sha256,
                    "treesitter_ts_v1",
                    symbol,
                    "method",
                    parent,
                    None,
                    seen,
                ));
            }
            return;
        }
        "interface_declaration" => {
            if let Some(name_node) = node.child_by_field_name("name") {
                let name = node_text(name_node, source).trim().to_string();
                units.push(build_unit(
                    node,
                    source,
                    rel_path,
                    file_sha256,
                    "treesitter_ts_v1",
                    name,
                    "interface",
                    None,
                    None,
                    seen,
                ));
            }
            return;
        }
        "type_alias_declaration" => {
            if let Some(name_node) = node.child_by_field_name("name") {
                let name = node_text(name_node, source).trim().to_string();
                units.push(build_unit(
                    node,
                    source,
                    rel_path,
                    file_sha256,
                    "treesitter_ts_v1",
                    name,
                    "type_alias",
                    None,
                    None,
                    seen,
                ));
            }
            return;
        }
        "lexical_declaration" => {
            // Only arrow_function and function_expression initializers are #function (GAP-3-07)
            let mut cursor = node.walk();
            for child in node.children(&mut cursor) {
                if child.kind() == "variable_declarator" {
                    if let (Some(n), Some(v)) =
                        (child.child_by_field_name("name"), child.child_by_field_name("value"))
                    {
                        if matches!(v.kind(), "arrow_function" | "function_expression") {
                            let name = node_text(n, source).trim().to_string();
                            let vis = ts_visibility(node, source);
                            units.push(build_unit(
                                node,
                                source,
                                rel_path,
                                file_sha256,
                                "treesitter_ts_v1",
                                name,
                                "function",
                                parent_class.map(|s| s.to_string()),
                                vis,
                                seen,
                            ));
                            return;
                        }
                    }
                }
            }
        }
        "call_expression" => {
            if let Some(func) = node.child_by_field_name("function") {
                let fname = node_text(func, source).trim();
                if matches!(fname, "it" | "test" | "it.only" | "test.only" | "it.skip" | "test.skip") {
                    let label = node
                        .child_by_field_name("arguments")
                        .and_then(|a| a.named_child(0))
                        .map(|s| {
                            node_text(s, source)
                                .trim_matches(&['\'', '"', '`'][..])
                                .to_string()
                        })
                        .unwrap_or_else(|| "test_case".into());
                    units.push(build_unit(
                        node,
                        source,
                        rel_path,
                        file_sha256,
                        "treesitter_ts_v1",
                        format!("test: {}", label),
                        "test_case",
                        None,
                        None,
                        seen,
                    ));
                    return;
                }
            }
        }
        _ => {}
    }

    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        walk_ts(child, source, rel_path, file_sha256, parent_class, units, seen);
    }
}

fn walk_ts_refs(
    node: Node,
    source: &str,
    rel_path: &str,
    units: &[NormalizedUnit],
    refs: &mut Vec<StaticReference>,
    _unresolved: &mut Vec<UnresolvedItem>,
    dedup: &mut HashSet<(String, String, String)>,
) {
    match node.kind() {
        "import_statement" => {
            if let Some(src) = node.child_by_field_name("source") {
                let target = node_text(src, source)
                    .trim_matches(&['\'', '"'][..])
                    .to_string();
                let from = enclosing_identity(node, units, rel_path);
                let mut bindings = Vec::new();
                let mut ic = node.walk();
                for ch in node.children(&mut ic) {
                    if ch.kind() == "import_clause" {
                        let mut cc = ch.walk();
                        for part in ch.children(&mut cc) {
                            match part.kind() {
                                "identifier" => {
                                    let local = node_text(part, source).trim().to_string();
                                    bindings.push(ImportBinding {
                                        imported_name: "default".into(),
                                        local_alias: local,
                                        is_namespace: false,
                                    });
                                }
                                "namespace_import" => {
                                    let mut nc = part.walk();
                                    for np in part.children(&mut nc) {
                                        if np.kind() == "identifier" {
                                            bindings.push(ImportBinding {
                                                imported_name: "*".into(),
                                                local_alias: node_text(np, source).trim().to_string(),
                                                is_namespace: true,
                                            });
                                        }
                                    }
                                }
                                "named_imports" => {
                                    let mut nic = part.walk();
                                    for spec in part.children(&mut nic) {
                                        if spec.kind() == "import_specifier" {
                                            if let Some(name_n) = spec.child_by_field_name("name") {
                                                let orig = node_text(name_n, source).trim().to_string();
                                                let alias = spec
                                                    .child_by_field_name("alias")
                                                    .map(|a| node_text(a, source).trim().to_string())
                                                    .unwrap_or_else(|| orig.clone());
                                                bindings.push(ImportBinding {
                                                    imported_name: orig,
                                                    local_alias: alias,
                                                    is_namespace: false,
                                                });
                                            }
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                }
                if dedup.insert((from.clone(), target.clone(), "imports".into())) {
                    refs.push(StaticReference {
                        from_ref: from,
                        to_ref: target,
                        epistemic_origin: "static_reference".into(),
                        semantic_type: "imports".into(),
                        resolution_status: "detected".into(),
                        target_identity: None,
                        line: node.start_position().row + 1,
                        import_bindings: bindings,
                    });
                }
            }
        }
        "export_statement" => {
            if let Some(src) = node.child_by_field_name("source") {
                let target = node_text(src, source)
                    .trim_matches(&['\'', '"'][..])
                    .to_string();
                let from = enclosing_identity(node, units, rel_path);
                let mut bindings = Vec::new();
                let mut ec = node.walk();
                for ch in node.children(&mut ec) {
                    if ch.kind() == "export_clause" {
                        let mut sc = ch.walk();
                        for spec in ch.children(&mut sc) {
                            if spec.kind() == "export_specifier" {
                                if let Some(name_n) = spec.child_by_field_name("name") {
                                    let orig = node_text(name_n, source).trim().to_string();
                                    let alias = spec
                                        .child_by_field_name("alias")
                                        .map(|a| node_text(a, source).trim().to_string())
                                        .unwrap_or_else(|| orig.clone());
                                    bindings.push(ImportBinding {
                                        imported_name: orig,
                                        local_alias: alias,
                                        is_namespace: false,
                                    });
                                }
                            }
                        }
                    } else if ch.kind() == "*" || ch.kind() == "namespace_export" {
                        bindings.push(ImportBinding {
                            imported_name: "*".into(),
                            local_alias: "*".into(),
                            is_namespace: true,
                        });
                    }
                }
                if dedup.insert((from.clone(), target.clone(), "reexports".into())) {
                    refs.push(StaticReference {
                        from_ref: from,
                        to_ref: target,
                        epistemic_origin: "static_reference".into(),
                        semantic_type: "reexports".into(),
                        resolution_status: "detected".into(),
                        target_identity: None,
                        line: node.start_position().row + 1,
                        import_bindings: bindings,
                    });
                }
            } else {
                let from = enclosing_identity(node, units, rel_path);
                let mut bindings = Vec::new();
                let mut ec = node.walk();
                for ch in node.children(&mut ec) {
                    if ch.kind() == "export_clause" {
                        let mut sc = ch.walk();
                        for spec in ch.children(&mut sc) {
                            if spec.kind() == "export_specifier" {
                                if let Some(name_n) = spec.child_by_field_name("name") {
                                    let orig = node_text(name_n, source).trim().to_string();
                                    let alias = spec
                                        .child_by_field_name("alias")
                                        .map(|a| node_text(a, source).trim().to_string())
                                        .unwrap_or_else(|| orig.clone());
                                    bindings.push(ImportBinding {
                                        imported_name: orig,
                                        local_alias: alias,
                                        is_namespace: false,
                                    });
                                }
                            }
                        }
                    }
                }
                if !bindings.is_empty()
                    && dedup.insert((from.clone(), "__local__".into(), "local_exports".into()))
                {
                    refs.push(StaticReference {
                        from_ref: from,
                        to_ref: "__local__".into(),
                        epistemic_origin: "static_reference".into(),
                        semantic_type: "local_exports".into(),
                        resolution_status: "detected".into(),
                        target_identity: None,
                        line: node.start_position().row + 1,
                        import_bindings: bindings,
                    });
                }
            }
        }
        "new_expression" => {
            if let Some(ctor) = node.child_by_field_name("constructor") {
                let target = normalize_ts_callee(ctor, source);
                if !target.is_empty() && !is_ts_builtin_call(&target, units, refs) {
                    let from = enclosing_identity(node, units, rel_path);
                    let (res_status, tid) = resolve_target_identity(&target, units);
                    if dedup.insert((from.clone(), target.clone(), "instantiates".into())) {
                        refs.push(StaticReference {
                            from_ref: from,
                            to_ref: target,
                            epistemic_origin: "static_reference".into(),
                            semantic_type: "instantiates".into(),
                            resolution_status: res_status,
                            target_identity: tid,
                            line: node.start_position().row + 1,
                            import_bindings: Vec::new(),
                        });
                    }
                }
            }
        }
        "variable_declarator" => {
            if let (Some(name_n), Some(val_n)) =
                (node.child_by_field_name("name"), node.child_by_field_name("value"))
            {
                if val_n.kind() == "new_expression" {
                    let var_name = node_text(name_n, source).trim().to_string();
                    if let Some(ctor) = val_n.child_by_field_name("constructor") {
                        let class_name = normalize_ts_callee(ctor, source);
                        if !var_name.is_empty()
                            && !class_name.is_empty()
                            && !is_ts_reassigned_in_file(node, source, &var_name)
                        {
                            let from = enclosing_identity(node, units, rel_path);
                            if dedup.insert((
                                from.clone(),
                                format!("{}={}", var_name, class_name),
                                "instance_binding".into(),
                            )) {
                                refs.push(StaticReference {
                                    from_ref: from,
                                    to_ref: class_name.clone(),
                                    epistemic_origin: "static_reference".into(),
                                    semantic_type: "instance_binding".into(),
                                    resolution_status: "detected".into(),
                                    target_identity: None,
                                    line: node.start_position().row + 1,
                                    import_bindings: vec![ImportBinding {
                                        imported_name: class_name,
                                        local_alias: var_name,
                                        is_namespace: false,
                                    }],
                                });
                            }
                        }
                    }
                }
            }
        }
        "call_expression" => {
            if let Some(func) = node.child_by_field_name("function") {
                let target = normalize_ts_callee(func, source);
                if !target.is_empty() && !is_ts_builtin_call(&target, units, refs) {
                    let from = enclosing_identity(node, units, rel_path);
                    let (res_status, tid) = resolve_target_identity(&target, units);
                    if dedup.insert((from.clone(), target.clone(), "calls".into())) {
                        refs.push(StaticReference {
                            from_ref: from,
                            to_ref: target,
                            epistemic_origin: "static_reference".into(),
                            semantic_type: "calls".into(),
                            resolution_status: res_status,
                            target_identity: tid,
                            line: node.start_position().row + 1,
                            import_bindings: Vec::new(),
                        });
                    }
                }
            }
        }
        _ => {}
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        walk_ts_refs(child, source, rel_path, units, refs, _unresolved, dedup);
    }
}

fn normalize_ts_callee(node: Node, source: &str) -> String {
    let raw = match node.kind() {
        "member_expression" => {
            let obj_s = node
                .child_by_field_name("object")
                .map(|o| {
                    if o.kind() == "call_expression" {
                        o.child_by_field_name("function")
                            .map(|f| format!("{}()", normalize_ts_callee(f, source)))
                            .unwrap_or_else(|| "()".into())
                    } else {
                        normalize_ts_callee(o, source)
                    }
                })
                .unwrap_or_default();
            let prop_s = node
                .child_by_field_name("property")
                .map(|p| node_text(p, source).trim().to_string())
                .unwrap_or_default();
            if obj_s.is_empty() {
                prop_s
            } else if prop_s.is_empty() {
                obj_s
            } else {
                format!("{}.{}", obj_s, prop_s)
            }
        }
        _ => node_text(node, source)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" "),
    };
    if raw.chars().count() > 80 {
        let prefix: String = raw.chars().take(77).collect();
        format!("{}...", prefix)
    } else {
        raw
    }
}

fn is_ts_builtin_call(
    target: &str,
    units: &[NormalizedUnit],
    refs: &[StaticReference],
) -> bool {
    let root = target.split(&['.', '('][..]).next().unwrap_or(target);
    let is_local_symbol = units
        .iter()
        .any(|u| u.symbol == root || u.symbol.split('.').next() == Some(root));
    let is_imported_symbol = refs.iter().any(|r| {
        r.semantic_type == "imports"
            && r.import_bindings.iter().any(|b| b.local_alias == root)
    });
    if is_local_symbol || is_imported_symbol {
        return false;
    }

    matches!(
        root,
        "console"
            | "Number"
            | "String"
            | "Boolean"
            | "Symbol"
            | "BigInt"
            | "parseInt"
            | "parseFloat"
            | "isNaN"
            | "isFinite"
            | "JSON"
            | "Math"
            | "Object"
            | "Array"
            | "Promise"
            | "Date"
            | "RegExp"
            | "Error"
            | "TypeError"
            | "RangeError"
            | "Map"
            | "Set"
            | "WeakMap"
            | "WeakSet"
            | "Buffer"
            | "setTimeout"
            | "clearTimeout"
            | "setInterval"
            | "clearInterval"
            | "queueMicrotask"
            | "encodeURIComponent"
            | "decodeURIComponent"
            | "encodeURI"
            | "decodeURI"
    ) || matches!(target, "process.exit" | "process.cwd" | "process.nextTick")
}

/// Comprobación conservadora a nivel de archivo completo (sin análisis de scopes) para detectar
/// reasignaciones o múltiples declaraciones de un identificador de instancia (`var_name`).
///
/// Límite conocido: si dos ámbitos distintos dentro del mismo archivo declaran una variable
/// homónima (p. ej. `const db = new ...` en dos funciones), `decl_count > 1` hace que ambas
/// permanezcan sin resolver para evitar falsos positivos entre instancias.
fn is_ts_reassigned_in_file(declarator: Node, source: &str, var_name: &str) -> bool {
    let mut root = declarator;
    while let Some(p) = root.parent() {
        root = p;
    }
    fn scan(n: Node, source: &str, var_name: &str, decl_count: &mut usize) -> bool {
        match n.kind() {
            "assignment_expression" | "augmented_assignment_expression" => {
                if let Some(left) = n.child_by_field_name("left") {
                    if node_text(left, source).trim() == var_name {
                        return true;
                    }
                }
            }
            "variable_declarator" => {
                if let Some(name_n) = n.child_by_field_name("name") {
                    if node_text(name_n, source).trim() == var_name {
                        *decl_count += 1;
                        if *decl_count > 1 {
                            return true;
                        }
                    }
                }
            }
            _ => {}
        }
        let mut c = n.walk();
        for ch in n.children(&mut c) {
            if scan(ch, source, var_name, decl_count) {
                return true;
            }
        }
        false
    }
    let mut decl_count = 0usize;
    scan(root, source, var_name, &mut decl_count)
}

// ============================================================================
// 3. Go AST Adapter (tree-sitter-go)
// ============================================================================

pub struct GoAstAdapter;

impl AstAdapter for GoAstAdapter {
    fn metadata(&self) -> AstAdapterMetadata {
        AstAdapterMetadata {
            analyzer_id: "treesitter_go_v1".into(),
            language: "go".into(),
            extensions: vec![".go".into()],
            grammar_version: "0.23".into(),
            supported_nodes: vec![
                "function_declaration".into(),
                "method_declaration".into(),
                "type_spec".into(),
                "test_case".into(),
            ],
            resolvable_refs: vec!["calls".into(), "imports".into()],
            known_limitations: vec![
                "Interfaces implícitas (duck typing) y reflexión requieren análisis inter-archivo".into(),
            ],
        }
    }

    fn supports(&self, rel_path: &str) -> bool {
        Path::new(rel_path)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("go"))
            .unwrap_or(false)
    }

    fn language_for(&self, _rel_path: &str) -> Language {
        tree_sitter_go::LANGUAGE.into()
    }

    fn extract_units(
        &self,
        tree: &Tree,
        source: &str,
        rel_path: &str,
        file_sha256: &str,
    ) -> Vec<NormalizedUnit> {
        let mut units = Vec::new();
        let mut seen = HashMap::new();
        walk_go(tree.root_node(), source, rel_path, file_sha256, &mut units, &mut seen);
        units
    }

    fn extract_references(
        &self,
        tree: &Tree,
        source: &str,
        rel_path: &str,
        units: &[NormalizedUnit],
    ) -> (Vec<StaticReference>, Vec<UnresolvedItem>) {
        let mut refs = Vec::new();
        let mut unresolved = Vec::new();
        let mut dedup = HashSet::new();
        walk_go_refs(
            tree.root_node(),
            source,
            rel_path,
            units,
            &mut refs,
            &mut unresolved,
            &mut dedup,
        );
        (refs, unresolved)
    }
}

fn go_receiver_type(node: Node, source: &str) -> Option<String> {
    let recv = node.child_by_field_name("receiver")?;
    let raw = node_text(recv, source);
    // e.g. "(engine *Engine)" or "(c Context)"
    let inner = raw.trim().trim_start_matches('(').trim_end_matches(')');
    let last_tok = inner.split_whitespace().last()?;
    let clean = last_tok.trim_start_matches('*').split('[').next()?.trim();
    if clean.is_empty() {
        None
    } else {
        Some(clean.to_string())
    }
}

fn walk_go(
    node: Node,
    source: &str,
    rel_path: &str,
    file_sha256: &str,
    units: &mut Vec<NormalizedUnit>,
    seen: &mut HashMap<String, usize>,
) {
    match node.kind() {
        "function_declaration" => {
            if let Some(name_node) = node.child_by_field_name("name") {
                let name = node_text(name_node, source).trim().to_string();
                let kind = if rel_path.ends_with("_test.go")
                    && (name.starts_with("Test") || name.starts_with("Benchmark"))
                {
                    "test_case"
                } else {
                    "function"
                };
                units.push(build_unit(
                    node,
                    source,
                    rel_path,
                    file_sha256,
                    "treesitter_go_v1",
                    name,
                    kind,
                    None,
                    None,
                    seen,
                ));
            }
            return;
        }
        "method_declaration" => {
            if let Some(name_node) = node.child_by_field_name("name") {
                let mname = node_text(name_node, source).trim().to_string();
                let recv = go_receiver_type(node, source);
                let symbol = match &recv {
                    Some(r) => format!("{}.{}", r, mname),
                    None => mname,
                };
                units.push(build_unit(
                    node,
                    source,
                    rel_path,
                    file_sha256,
                    "treesitter_go_v1",
                    symbol,
                    "method",
                    recv,
                    None,
                    seen,
                ));
            }
            return;
        }
        "type_spec" => {
            if let Some(name_node) = node.child_by_field_name("name") {
                let name = node_text(name_node, source).trim().to_string();
                let kind = match node.child_by_field_name("type").map(|t| t.kind()) {
                    Some("struct_type") => "struct",
                    Some("interface_type") => "interface",
                    _ => "type_alias",
                };
                units.push(build_unit(
                    node,
                    source,
                    rel_path,
                    file_sha256,
                    "treesitter_go_v1",
                    name,
                    kind,
                    None,
                    None,
                    seen,
                ));
            }
            return;
        }
        _ => {}
    }

    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        walk_go(child, source, rel_path, file_sha256, units, seen);
    }
}

fn walk_go_refs(
    node: Node,
    source: &str,
    rel_path: &str,
    units: &[NormalizedUnit],
    refs: &mut Vec<StaticReference>,
    _unresolved: &mut Vec<UnresolvedItem>,
    dedup: &mut HashSet<(String, String, String)>,
) {
    match node.kind() {
        "package_clause" => {
            let mut pc = node.walk();
            for ch in node.children(&mut pc) {
                if ch.kind() == "package_identifier" {
                    let pkg = node_text(ch, source).trim().to_string();
                    if dedup.insert((rel_path.to_string(), pkg.clone(), "package_decl".into())) {
                        refs.push(StaticReference {
                            from_ref: rel_path.to_string(),
                            to_ref: pkg,
                            epistemic_origin: "static_reference".into(),
                            semantic_type: "package_decl".into(),
                            resolution_status: "detected".into(),
                            target_identity: None,
                            line: node.start_position().row + 1,
                            import_bindings: Vec::new(),
                        });
                    }
                }
            }
        }
        "import_spec" => {
            if let Some(path_node) = node.child_by_field_name("path") {
                let target = node_text(path_node, source)
                    .trim_matches('"')
                    .to_string();
                let from = enclosing_identity(node, units, rel_path);
                let mut bindings = Vec::new();
                if let Some(alias_node) = node.child_by_field_name("name") {
                    let alias = node_text(alias_node, source).trim().to_string();
                    let pkg_stem = Path::new(&target)
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or(&target)
                        .to_string();
                    if !alias.is_empty() && alias != "." && alias != "_" {
                        bindings.push(ImportBinding {
                            imported_name: pkg_stem,
                            local_alias: alias,
                            is_namespace: true,
                        });
                    }
                }
                if dedup.insert((from.clone(), target.clone(), "imports".into())) {
                    refs.push(StaticReference {
                        from_ref: from,
                        to_ref: target,
                        epistemic_origin: "static_reference".into(),
                        semantic_type: "imports".into(),
                        resolution_status: "detected".into(),
                        target_identity: None,
                        line: node.start_position().row + 1,
                        import_bindings: bindings,
                    });
                }
            }
        }
        "call_expression" => {
            if let Some(func) = node.child_by_field_name("function") {
                let target = node_text(func, source).trim().to_string();
                let from = enclosing_identity(node, units, rel_path);
                let (res_status, tid) = resolve_target_identity(&target, units);
                if dedup.insert((from.clone(), target.clone(), "calls".into())) {
                    refs.push(StaticReference {
                        from_ref: from,
                        to_ref: target,
                        epistemic_origin: "static_reference".into(),
                        semantic_type: "calls".into(),
                        resolution_status: res_status,
                        target_identity: tid,
                        line: node.start_position().row + 1,
                        import_bindings: Vec::new(),
                    });
                }
            }
        }
        _ => {}
    }

    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        walk_go_refs(child, source, rel_path, units, refs, _unresolved, dedup);
    }
}

pub fn select_ast_adapter(rel_path: &str) -> Option<Box<dyn AstAdapter>> {
    let rust = RustAstAdapter;
    if rust.supports(rel_path) {
        return Some(Box::new(rust));
    }
    let ts = TypeScriptAstAdapter;
    if ts.supports(rel_path) {
        return Some(Box::new(ts));
    }
    let go = GoAstAdapter;
    if go.supports(rel_path) {
        return Some(Box::new(go));
    }
    None
}


pub struct SvelteScriptExtraction {
    pub units: Vec<NormalizedUnit>,
    pub static_refs: Vec<StaticReference>,
    pub unresolved_items: Vec<UnresolvedItem>,
    pub coverage: CoverageReport,
}

fn find_svelte_tag_ranges(source: &str, tag: &str) -> Vec<(usize, usize, usize, usize, String)> {
    let bytes = source.as_bytes();
    let lower = source.to_ascii_lowercase();
    let open_pat = format!("<{}", tag);
    let close_pat = format!("</{}>", tag);
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos < lower.len() {
        if lower[pos..].starts_with("<!--") {
            if let Some(end_c) = lower[pos + 4..].find("-->") {
                pos += 4 + end_c + 3;
                continue;
            } else {
                break;
            }
        }
        if lower[pos..].starts_with(&open_pat) {
            let after_tag = pos + open_pat.len();
            let next_ch = bytes.get(after_tag).copied();
            if matches!(next_ch, Some(b'>') | Some(b' ') | Some(b'\t') | Some(b'\r') | Some(b'\n') | Some(b'/')) {
                if let Some(gt_rel) = lower[after_tag..].find('>') {
                    let attrs = lower[after_tag..after_tag + gt_rel].to_string();
                    let content_start = after_tag + gt_rel + 1;
                    if let Some(close_rel) = lower[content_start..].find(&close_pat) {
                        let content_end = content_start + close_rel;
                        let tag_end = content_end + close_pat.len();
                        out.push((pos, content_start, content_end, tag_end, attrs));
                        pos = tag_end;
                        continue;
                    }
                }
            }
        }
        let ch_len = source[pos..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
        pos += ch_len;
    }
    out
}

fn byte_to_line_1based(source: &str, byte_idx: usize) -> usize {
    let clamped = byte_idx.min(source.len());
    source[..clamped].bytes().filter(|&b| b == b'\n').count() + 1
}

pub fn extract_svelte_script_ast(
    rel_path: &str,
    full_source: &str,
    file_sha256: &str,
) -> SvelteScriptExtraction {
    let script_ranges = find_svelte_tag_ranges(full_source, "script");
    let style_ranges = find_svelte_tag_ranges(full_source, "style");

    let mut units: Vec<NormalizedUnit> = Vec::new();
    let mut static_refs: Vec<StaticReference> = Vec::new();
    let mut unresolved_items: Vec<UnresolvedItem> = Vec::new();
    let mut parsed_ok = true;
    let mut syntax_error_nodes = 0usize;
    let mut seen_identities: HashMap<String, usize> = HashMap::new();
    let mut dedup_refs: HashSet<(String, String, String)> = HashSet::new();

    for &(_, content_start, content_end, _, ref attrs) in &script_ranges {
        let script_src = &full_source[content_start..content_end];
        if script_src.trim().is_empty() {
            continue;
        }
        let line_offset = full_source[..content_start]
            .bytes()
            .filter(|&b| b == b'\n')
            .count();

        let lang: Language = if attrs.contains("lang=\"tsx\"") || attrs.contains("lang='tsx'") {
            tree_sitter_typescript::LANGUAGE_TSX.into()
        } else if attrs.contains("lang=\"ts\"") || attrs.contains("lang='ts'") {
            tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into()
        } else {
            tree_sitter_javascript::LANGUAGE.into()
        };

        let mut parser = Parser::new();
        if parser.set_language(&lang).is_err() {
            parsed_ok = false;
            continue;
        }
        let Some(tree) = parser.parse(script_src, None) else {
            parsed_ok = false;
            continue;
        };

        let mut sub_units = Vec::new();
        walk_ts(
            tree.root_node(),
            script_src,
            rel_path,
            file_sha256,
            None,
            &mut sub_units,
            &mut seen_identities,
        );
        for u in &mut sub_units {
            u.line_start += line_offset;
            u.line_end += line_offset;
            u.byte_start += content_start;
            u.byte_end += content_start;
            u.analyzer_id = "svelte_script_v1".to_string();
        }

        let mut sub_refs = Vec::new();
        let mut sub_unresolved = Vec::new();
        walk_ts_refs(
            tree.root_node(),
            script_src,
            rel_path,
            &sub_units,
            &mut sub_refs,
            &mut sub_unresolved,
            &mut dedup_refs,
        );
        for r in &mut sub_refs {
            r.line += line_offset;
        }
        for u in &mut sub_unresolved {
            u.line_start += line_offset;
            u.line_end += line_offset;
        }

        let cov = TypeScriptAstAdapter.report_coverage(&tree, &sub_units, &mut sub_unresolved);
        if !cov.parsed_ok {
            parsed_ok = false;
        }
        syntax_error_nodes += cov.syntax_error_nodes;

        units.extend(sub_units);
        static_refs.extend(sub_refs);
        unresolved_items.extend(sub_unresolved);
    }

    let mut non_script_spans: Vec<(usize, usize)> = Vec::new();
    for &(ts, _, _, te, _) in &script_ranges {
        non_script_spans.push((ts, te));
    }
    for &(sts, _, _, ste, _) in &style_ranges {
        non_script_spans.push((sts, ste));
    }
    non_script_spans.sort_by_key(|&(s, _)| s);

    let mut markup_ranges: Vec<(usize, usize)> = Vec::new();
    let mut cursor = 0usize;
    for (s, e) in non_script_spans {
        if cursor < s && !full_source[cursor..s].trim().is_empty() {
            markup_ranges.push((cursor, s));
        }
        cursor = cursor.max(e);
    }
    if cursor < full_source.len() && !full_source[cursor..].trim().is_empty() {
        markup_ranges.push((cursor, full_source.len()));
    }

    let mut meaningful_markup: Vec<(usize, usize)> = Vec::new();
    for (ms, me) in markup_ranges {
        let slice = &full_source[ms..me];
        let mut stripped = String::new();
        let mut p = 0usize;
        while p < slice.len() {
            if slice[p..].starts_with("<!--") {
                if let Some(end_c) = slice[p + 4..].find("-->") {
                    p += 4 + end_c + 3;
                    continue;
                } else {
                    break;
                }
            }
            let ch_len = slice[p..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
            stripped.push_str(&slice[p..p + ch_len]);
            p += ch_len;
        }
        if !stripped.trim().is_empty() {
            meaningful_markup.push((ms, me));
        }
    }

    if let (Some(&(first_s, _)), Some(&(_, last_e))) = (meaningful_markup.first(), meaningful_markup.last()) {
        let line_start = byte_to_line_1based(full_source, first_s);
        let line_end = byte_to_line_1based(full_source, last_e.saturating_sub(1)).max(line_start);
        let tpl_slice = &full_source[first_s..last_e];
        units.push(NormalizedUnit {
            symbol: "svelte_template".to_string(),
            symbol_identity: format!("{}::svelte_template#template_block", rel_path),
            kind: "template_block".to_string(),
            node_type: "svelte_template".to_string(),
            parent_symbol: None,
            visibility: Some("export_default".to_string()),
            signature: "<template>".to_string(),
            line_start,
            line_end,
            byte_start: first_s,
            byte_end: last_e,
            block_sha256: sha256_bytes(tpl_slice.as_bytes()),
            file_sha256: file_sha256.to_string(),
            analyzer_id: "svelte_script_v1".to_string(),
        });
        unresolved_items.push(UnresolvedItem {
            category: "unsupported_construct".to_string(),
            detail: "El markup <template> de .svelte no se analiza estáticamente; las referencias provienen únicamente de <script>.".to_string(),
            line_start,
            line_end,
        });
    }

    for (idx, &(sts, _, _, ste, _)) in style_ranges.iter().enumerate() {
        let line_start = byte_to_line_1based(full_source, sts);
        let line_end = byte_to_line_1based(full_source, ste.saturating_sub(1)).max(line_start);
        let sym = if idx == 0 {
            "svelte_style".to_string()
        } else {
            format!("svelte_style_{}", idx + 1)
        };
        let style_slice = &full_source[sts..ste];
        units.push(NormalizedUnit {
            symbol: sym.clone(),
            symbol_identity: format!("{}::{}#style_block", rel_path, sym),
            kind: "style_block".to_string(),
            node_type: "svelte_style".to_string(),
            parent_symbol: None,
            visibility: None,
            signature: "<style>".to_string(),
            line_start,
            line_end,
            byte_start: sts,
            byte_end: ste,
            block_sha256: sha256_bytes(style_slice.as_bytes()),
            file_sha256: file_sha256.to_string(),
            analyzer_id: "svelte_script_v1".to_string(),
        });
    }

    let coverage = CoverageReport {
        metadata: AstAdapterMetadata {
            analyzer_id: "svelte_script_v1".into(),
            language: "svelte_script".into(),
            extensions: vec![".svelte".into()],
            grammar_version: "0.23".into(),
            supported_nodes: vec![
                "function_declaration".into(),
                "method_definition".into(),
                "class_declaration".into(),
                "interface_declaration".into(),
                "type_alias_declaration".into(),
                "arrow_function_const".into(),
                "template_block".into(),
                "style_block".into(),
            ],
            resolvable_refs: vec!["calls".into(), "imports".into()],
            known_limitations: vec![
                "Solo analiza bloques <script>; el markup <template> no tiene parser AST completo.".into(),
            ],
        },
        parsed_ok,
        syntax_error_nodes,
        blocks_extracted: units.len(),
        fallback_used: false,
    };

    SvelteScriptExtraction {
        units,
        static_refs,
        unresolved_items,
        coverage,
    }
}
