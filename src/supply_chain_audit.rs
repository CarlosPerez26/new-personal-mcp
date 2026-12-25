use crate::git_util::{current_git_ref, sha256_bytes};
use crate::models::{NextStep, ToolEnvelope};
use crate::profile::load_profile_for_repo;
use crate::supply_chain::{compute_dependency_inventory_with_profile, DependencyEntry};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::Path;
use std::time::Duration;

const DEFAULT_TIMEOUT_MS: u64 = 10_000;
const MAX_TIMEOUT_MS: u64 = 60_000;
const DEFAULT_MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;
const MAX_RESPONSE_BYTES_CAP: usize = 64 * 1024 * 1024;
const DEFAULT_OSV_URL: &str = "https://api.osv.dev";
const DEFAULT_KEV_URL: &str =
    "https://www.cisa.gov/sites/default/files/feeds/known_exploited_vulnerabilities.json";
const DEFAULT_EPSS_URL: &str = "https://api.first.org/data/v1/epss";

#[derive(Debug, Clone, Serialize)]
pub struct SourceResultEntry {
    pub source: String,
    pub source_status: String,
    pub dataset_id_or_version: Option<String>,
    pub source_updated_at: Option<String>,
    pub checked_at: Option<String>,
    pub error_or_limitation: Option<String>,
    pub data_received: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct AuditFinding {
    pub evidence_source: String,
    pub source: String,
    pub advisory_id: String,
    pub aliases: Vec<String>,
    pub advisory_kind: String,
    pub dataset_id_or_version: Option<String>,
    pub source_updated_at: Option<String>,
    pub checked_at: String,
    pub query_result: String,
    pub advisory_urls: Vec<String>,
    pub limitations: Vec<String>,
    pub affected_range: Option<String>,
    pub patched_versions: Option<Vec<String>>,
    pub cvss_vector: Option<String>,
    pub cvss_score: Option<f64>,
    pub epss_score: Option<f64>,
    pub epss_percentile: Option<f64>,
    pub cisa_kev: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct AuditedPackageReport {
    pub ecosystem: String,
    pub name: String,
    pub resolved_version: Option<String>,
    pub declared_requirement: Option<String>,
    pub dependency_kind: String,
    pub source_file: String,
    pub line_start: usize,
    pub line_end: usize,
    pub lockfile_inventory_status: String,
    pub usage_reachability_status: String,
    pub usage_sites: Vec<crate::supply_chain::UsageSite>,
    pub dependency_edges: Vec<String>,
    pub vulnerability_status: String,
    pub fix_status: String,
    pub query_status: String,
    pub findings: Vec<AuditFinding>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CoverageMatrixEntry {
    pub layer: String,
    pub status: String,
    pub details: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DependencyAuditReport {
    pub lockfile_inventory_status: String,
    pub query_status: String,
    pub sources_requested: Vec<String>,
    pub sources_completed: Vec<String>,
    pub source_results: Vec<SourceResultEntry>,
    pub packages: Vec<AuditedPackageReport>,
    pub coverage_matrix: Vec<CoverageMatrixEntry>,
}

fn now_rfc3339() -> String {
    crate::git_util::now_utc_rfc3339()
}

fn build_ureq_agent(timeout_ms: u64) -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::Rustls)
        .root_certs(ureq::tls::RootCerts::WebPki)
        .build();
    let config = ureq::Agent::config_builder()
        .tls_config(tls)
        .max_redirects(0)
        .timeout_connect(Some(Duration::from_millis(timeout_ms)))
        .timeout_recv_body(Some(Duration::from_millis(timeout_ms)))
        .timeout_global(Some(Duration::from_millis(timeout_ms.saturating_mul(2))))
        .build();
    ureq::Agent::new_with_config(config)
}

fn read_bounded_json(
    resp: ureq::http::Response<ureq::Body>,
    max_bytes: usize,
) -> Result<Value, String> {
    let mut reader = resp
        .into_body()
        .into_reader()
        .take((max_bytes as u64).saturating_add(1));
    let mut buf = Vec::new();
    reader
        .read_to_end(&mut buf)
        .map_err(|e| format!("Error leyendo respuesta HTTP: {}", e))?;
    if buf.len() > max_bytes {
        return Err(format!(
            "Respuesta HTTP excede límite máximo de {} bytes",
            max_bytes
        ));
    }
    serde_json::from_slice(&buf).map_err(|e| format!("JSON inválido en respuesta HTTP: {}", e))
}

fn http_get_json(agent: &ureq::Agent, url: &str, max_bytes: usize) -> Result<Value, String> {
    let resp = agent
        .get(url)
        .call()
        .map_err(|e| format!("Error HTTP GET {}: {}", url, e))?;
    read_bounded_json(resp, max_bytes)
}

fn http_post_json(
    agent: &ureq::Agent,
    url: &str,
    body: &Value,
    max_bytes: usize,
) -> Result<Value, String> {
    let payload = serde_json::to_vec(body).map_err(|e| e.to_string())?;
    let resp = agent
        .post(url)
        .header("Content-Type", "application/json")
        .send(payload.as_slice())
        .map_err(|e| format!("Error HTTP POST {}: {}", url, e))?;
    read_bounded_json(resp, max_bytes)
}

#[derive(Clone)]
struct RawAdvisory {
    evidence_source: String,
    source: String,
    advisory_id: String,
    aliases: Vec<String>,
    advisory_kind: String,
    dataset_id_or_version: Option<String>,
    source_updated_at: Option<String>,
    checked_at: String,
    advisory_urls: Vec<String>,
    limitations: Vec<String>,
    affected_range: Option<String>,
    patched_versions: Vec<String>,
    cvss_vector: Option<String>,
    cvss_score: Option<f64>,
    patch_info_unknown: bool,
}

fn parse_osv_vuln_detail(
    vuln: &Value,
    pkg_name: &str,
    ecosystem: &str,
    checked_at: &str,
    detail_failed: bool,
    detail_err: Option<&str>,
) -> RawAdvisory {
    let id = vuln
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or("UNKNOWN")
        .to_string();
    let aliases: Vec<String> = vuln
        .get("aliases")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let modified = vuln
        .get("modified")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let urls: Vec<String> = vuln
        .get("references")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|r| r.get("url").and_then(|u| u.as_str()).map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();

    let mut advisory_kind = "vulnerability".to_string();
    if let Some(cats) = vuln
        .pointer("/database_specific/categories")
        .and_then(|v| v.as_array())
    {
        for c in cats {
            if let Some(cs) = c.as_str() {
                if cs.eq_ignore_ascii_case("unsound") {
                    advisory_kind = "unsound".to_string();
                    break;
                } else if cs.eq_ignore_ascii_case("unmaintained") {
                    advisory_kind = "unmaintained".to_string();
                    break;
                }
            }
        }
    }

    let mut patched_versions = Vec::new();
    let mut ranges_desc = Vec::new();
    let mut has_affected_range_info = false;
    if let Some(affected) = vuln.get("affected").and_then(|v| v.as_array()) {
        for aff in affected {
            let aff_pkg = aff
                .pointer("/package/name")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let aff_eco = aff
                .pointer("/package/ecosystem")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if (!aff_pkg.is_empty() && aff_pkg != pkg_name)
                || (!aff_eco.is_empty() && !aff_eco.eq_ignore_ascii_case(ecosystem))
            {
                continue;
            }
            if let Some(ranges) = aff.get("ranges").and_then(|v| v.as_array()) {
                if !ranges.is_empty() {
                    has_affected_range_info = true;
                }
                for r in ranges {
                    if let Some(events) = r.get("events").and_then(|v| v.as_array()) {
                        let mut intro: Option<String> = None;
                        for ev in events {
                            if let Some(i) = ev.get("introduced").and_then(|v| v.as_str()) {
                                intro = Some(i.to_string());
                            }
                            if let Some(f) = ev.get("fixed").and_then(|v| v.as_str()) {
                                patched_versions.push(f.to_string());
                                if let Some(ref iv) = intro {
                                    ranges_desc.push(format!(">={}, <{}", iv, f));
                                } else {
                                    ranges_desc.push(format!("<{}", f));
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    let cvss_vector = vuln
        .get("severity")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.first())
        .and_then(|s| s.get("score"))
        .and_then(|s| s.as_str())
        .map(|s| s.to_string());

    let mut limitations = Vec::new();
    if detail_failed {
        limitations.push(format!(
            "Fallo al descargar detalle /v1/vulns/{}: {}",
            id,
            detail_err.unwrap_or("error desconocido")
        ));
    }

    RawAdvisory {
        evidence_source: "osv".to_string(),
        source: "osv".to_string(),
        advisory_id: id,
        aliases,
        advisory_kind,
        dataset_id_or_version: Some("osv.dev/v1".to_string()),
        source_updated_at: modified,
        checked_at: checked_at.to_string(),
        advisory_urls: urls,
        limitations,
        affected_range: if ranges_desc.is_empty() {
            None
        } else {
            Some(ranges_desc.join("; "))
        },
        patched_versions,
        cvss_vector,
        cvss_score: None,
        patch_info_unknown: detail_failed || !has_affected_range_info,
    }
}

fn query_osv_source(
    agent: &ureq::Agent,
    base_url: &str,
    deps: &[DependencyEntry],
    max_bytes: usize,
) -> (SourceResultEntry, HashMap<usize, Vec<RawAdvisory>>) {
    let checked_at = now_rfc3339();
    let mut query_indices = Vec::new();
    let mut queries = Vec::new();
    for (idx, d) in deps.iter().enumerate() {
        let Some(ref ver) = d.resolved_version else {
            continue;
        };
        let eco = d.ecosystem.as_str();
        query_indices.push(idx);
        queries.push(json!({
            "package": { "name": d.name, "ecosystem": eco },
            "version": ver
        }));
    }

    if queries.is_empty() {
        return (
            SourceResultEntry {
                source: "osv".to_string(),
                source_status: "NOT_QUERIED".to_string(),
                dataset_id_or_version: None,
                source_updated_at: None,
                checked_at: None,
                error_or_limitation: Some(
                    "Ninguna dependencia con resolved_version para consultar en OSV".to_string(),
                ),
                data_received: 0,
            },
            HashMap::new(),
        );
    }

    let batch_url = format!("{}/v1/querybatch", base_url.trim_end_matches('/'));
    let batch_val = match http_post_json(agent, &batch_url, &json!({ "queries": queries }), max_bytes) {
        Ok(v) => v,
        Err(e) => {
            return (
                SourceResultEntry {
                    source: "osv".to_string(),
                    source_status: "INCONCLUSIVE".to_string(),
                    dataset_id_or_version: None,
                    source_updated_at: None,
                    checked_at: Some(checked_at),
                    error_or_limitation: Some(e),
                    data_received: 0,
                },
                HashMap::new(),
            );
        }
    };

    let Some(results) = batch_val.get("results").and_then(|v| v.as_array()) else {
        return (
            SourceResultEntry {
                source: "osv".to_string(),
                source_status: "INCONCLUSIVE".to_string(),
                dataset_id_or_version: Some("osv.dev/v1".to_string()),
                source_updated_at: None,
                checked_at: Some(checked_at),
                error_or_limitation: Some(
                    "Respuesta OSV /v1/querybatch sin arreglo obligatorio 'results'".to_string(),
                ),
                data_received: 0,
            },
            HashMap::new(),
        );
    };

    if results.len() != query_indices.len() {
        return (
            SourceResultEntry {
                source: "osv".to_string(),
                source_status: "INCONCLUSIVE".to_string(),
                dataset_id_or_version: Some("osv.dev/v1".to_string()),
                source_updated_at: None,
                checked_at: Some(checked_at),
                error_or_limitation: Some(format!(
                    "Cardinalidad OSV inconsistente: {} consultas enviadas, {} resultados recibidos; asociaciones posicionales descartadas",
                    query_indices.len(),
                    results.len()
                )),
                data_received: 0,
            },
            HashMap::new(),
        );
    }

    let mut vuln_cache: HashMap<String, Result<Value, String>> = HashMap::new();
    let mut advisories_by_dep: HashMap<usize, Vec<RawAdvisory>> = HashMap::new();
    let mut total_vulns = 0usize;
    let mut detail_failures = Vec::new();

    for (pos, res_item) in results.iter().enumerate() {
        let Some(&dep_idx) = query_indices.get(pos) else {
            break;
        };
        let dep = &deps[dep_idx];
        let Some(vulns) = res_item.get("vulns").and_then(|v| v.as_array()) else {
            continue;
        };
        for vref in vulns {
            let Some(vid) = vref.get("id").and_then(|v| v.as_str()) else {
                continue;
            };
            total_vulns += 1;
            let detail_res = if let Some(cached) = vuln_cache.get(vid) {
                cached.clone()
            } else {
                let vuln_url = format!("{}/v1/vulns/{}", base_url.trim_end_matches('/'), vid);
                let fetched = http_get_json(agent, &vuln_url, max_bytes);
                vuln_cache.insert(vid.to_string(), fetched.clone());
                fetched
            };
            let parsed = match detail_res {
                Ok(detail) => parse_osv_vuln_detail(
                    &detail,
                    &dep.name,
                    &dep.ecosystem,
                    &checked_at,
                    false,
                    None,
                ),
                Err(err) => {
                    detail_failures.push(format!("{}: {}", vid, err));
                    parse_osv_vuln_detail(
                        vref,
                        &dep.name,
                        &dep.ecosystem,
                        &checked_at,
                        true,
                        Some(&err),
                    )
                }
            };
            advisories_by_dep.entry(dep_idx).or_default().push(parsed);
        }
    }

    let (status, err) = if detail_failures.is_empty() {
        ("VERIFIED_COMPLETE".to_string(), None)
    } else {
        (
            "INCONCLUSIVE".to_string(),
            Some(format!(
                "Fallos al obtener detalle de advisories: {}",
                detail_failures.join("; ")
            )),
        )
    };

    (
        SourceResultEntry {
            source: "osv".to_string(),
            source_status: status,
            dataset_id_or_version: Some("osv.dev/v1".to_string()),
            source_updated_at: None,
            checked_at: Some(checked_at),
            error_or_limitation: err,
            data_received: total_vulns,
        },
        advisories_by_dep,
    )
}

fn query_offline_bundle(
    repo_root: &Path,
    bundle_rel: &str,
    expected_sha: Option<&str>,
    max_bytes: usize,
    deps: &[DependencyEntry],
) -> (SourceResultEntry, HashMap<usize, Vec<RawAdvisory>>) {
    let checked_at = now_rfc3339();
    let Some(exp_sha) = expected_sha.map(str::trim).filter(|s| !s.is_empty()) else {
        return (
            SourceResultEntry {
                source: "offline_bundle".to_string(),
                source_status: "INCONCLUSIVE".to_string(),
                dataset_id_or_version: None,
                source_updated_at: None,
                checked_at: Some(checked_at),
                error_or_limitation: Some(
                    "Falta parámetro obligatorio 'advisory_bundle_sha256' para validar integridad del bundle offline".to_string(),
                ),
                data_received: 0,
            },
            HashMap::new(),
        );
    };

    let norm = bundle_rel.replace('\\', "/");
    if norm.contains("..") || Path::new(&norm).is_absolute() {
        return (
            SourceResultEntry {
                source: "offline_bundle".to_string(),
                source_status: "INCONCLUSIVE".to_string(),
                dataset_id_or_version: None,
                source_updated_at: None,
                checked_at: Some(checked_at),
                error_or_limitation: Some(format!(
                    "Ruta de advisory_bundle_path inválida o fuera del repositorio: {}",
                    bundle_rel
                )),
                data_received: 0,
            },
            HashMap::new(),
        );
    }

    let Ok(canon_repo) = fs::canonicalize(repo_root) else {
        return (
            SourceResultEntry {
                source: "offline_bundle".to_string(),
                source_status: "INCONCLUSIVE".to_string(),
                dataset_id_or_version: None,
                source_updated_at: None,
                checked_at: Some(checked_at),
                error_or_limitation: Some("No se pudo canonicalizar repo_root".to_string()),
                data_received: 0,
            },
            HashMap::new(),
        );
    };

    let full_path = repo_root.join(&norm);
    let canon_bundle = match fs::canonicalize(&full_path) {
        Ok(p) => p,
        Err(e) => {
            return (
                SourceResultEntry {
                    source: "offline_bundle".to_string(),
                    source_status: "INCONCLUSIVE".to_string(),
                    dataset_id_or_version: None,
                    source_updated_at: None,
                    checked_at: Some(checked_at),
                    error_or_limitation: Some(format!(
                        "No se pudo resolver advisory_bundle_path '{}': {}",
                        norm, e
                    )),
                    data_received: 0,
                },
                HashMap::new(),
            );
        }
    };

    if !canon_bundle.starts_with(&canon_repo) {
        return (
            SourceResultEntry {
                source: "offline_bundle".to_string(),
                source_status: "INCONCLUSIVE".to_string(),
                dataset_id_or_version: None,
                source_updated_at: None,
                checked_at: Some(checked_at),
                error_or_limitation: Some(format!(
                    "advisory_bundle_path '{}' apunta fuera del repositorio (symlink o escape bloqueado)",
                    bundle_rel
                )),
                data_received: 0,
            },
            HashMap::new(),
        );
    }

    let file = match fs::File::open(&canon_bundle) {
        Ok(f) => f,
        Err(e) => {
            return (
                SourceResultEntry {
                    source: "offline_bundle".to_string(),
                    source_status: "INCONCLUSIVE".to_string(),
                    dataset_id_or_version: None,
                    source_updated_at: None,
                    checked_at: Some(checked_at),
                    error_or_limitation: Some(format!(
                        "No se pudo abrir '{}': {}",
                        norm, e
                    )),
                    data_received: 0,
                },
                HashMap::new(),
            );
        }
    };

    let mut bytes = Vec::new();
    if let Err(e) = file
        .take((max_bytes as u64).saturating_add(1))
        .read_to_end(&mut bytes)
    {
        return (
            SourceResultEntry {
                source: "offline_bundle".to_string(),
                source_status: "INCONCLUSIVE".to_string(),
                dataset_id_or_version: None,
                source_updated_at: None,
                checked_at: Some(checked_at),
                error_or_limitation: Some(format!("Error leyendo bundle: {}", e)),
                data_received: 0,
            },
            HashMap::new(),
        );
    }

    if bytes.len() > max_bytes {
        return (
            SourceResultEntry {
                source: "offline_bundle".to_string(),
                source_status: "INCONCLUSIVE".to_string(),
                dataset_id_or_version: None,
                source_updated_at: None,
                checked_at: Some(checked_at),
                error_or_limitation: Some(format!(
                    "Bundle offline excede límite máximo de {} bytes",
                    max_bytes
                )),
                data_received: 0,
            },
            HashMap::new(),
        );
    }

    let actual_sha = sha256_bytes(&bytes);
    if !exp_sha.eq_ignore_ascii_case(&actual_sha) {
        return (
            SourceResultEntry {
                source: "offline_bundle".to_string(),
                source_status: "INCONCLUSIVE".to_string(),
                dataset_id_or_version: Some(format!("sha256:{}", actual_sha)),
                source_updated_at: None,
                checked_at: Some(checked_at),
                error_or_limitation: Some(format!(
                    "SHA-256 del bundle no coincide (esperado {}, observado {})",
                    exp_sha, actual_sha
                )),
                data_received: 0,
            },
            HashMap::new(),
        );
    }

    let val: Value = match serde_json::from_slice(&bytes) {
        Ok(v) => v,
        Err(e) => {
            return (
                SourceResultEntry {
                    source: "offline_bundle".to_string(),
                    source_status: "INCONCLUSIVE".to_string(),
                    dataset_id_or_version: Some(format!("sha256:{}", actual_sha)),
                    source_updated_at: None,
                    checked_at: Some(checked_at),
                    error_or_limitation: Some(format!("JSON inválido en bundle: {}", e)),
                    data_received: 0,
                },
                HashMap::new(),
            );
        }
    };

    let Some(advisories) = val.get("advisories").and_then(|v| v.as_array()) else {
        return (
            SourceResultEntry {
                source: "offline_bundle".to_string(),
                source_status: "INCONCLUSIVE".to_string(),
                dataset_id_or_version: Some(format!("sha256:{}", actual_sha)),
                source_updated_at: None,
                checked_at: Some(checked_at),
                error_or_limitation: Some(
                    "Bundle offline inválido: falta arreglo obligatorio 'advisories'".to_string(),
                ),
                data_received: 0,
            },
            HashMap::new(),
        );
    };

    let dataset_id = val
        .get("dataset_id_or_version")
        .and_then(|v| v.as_str())
        .map(|s| format!("{} (sha256:{})", s, actual_sha))
        .unwrap_or_else(|| format!("sha256:{}", actual_sha));
    let source_updated_at = match val.get("source_updated_at") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => match crate::git_util::validate_rfc3339_timestamp(s) {
            Ok(valid) => Some(valid),
            Err(err) => {
                return (
                    SourceResultEntry {
                        source: "offline_bundle".to_string(),
                        source_status: "INCONCLUSIVE".to_string(),
                        dataset_id_or_version: Some(dataset_id),
                        source_updated_at: None,
                        checked_at: Some(checked_at),
                        error_or_limitation: Some(format!(
                            "Bundle offline inválido: 'source_updated_at' ({})",
                            err
                        )),
                        data_received: 0,
                    },
                    HashMap::new(),
                );
            }
        },
        Some(_) => {
            return (
                SourceResultEntry {
                    source: "offline_bundle".to_string(),
                    source_status: "INCONCLUSIVE".to_string(),
                    dataset_id_or_version: Some(dataset_id),
                    source_updated_at: None,
                    checked_at: Some(checked_at),
                    error_or_limitation: Some(
                        "Bundle offline inválido: 'source_updated_at' debe ser string RFC 3339"
                            .to_string(),
                    ),
                    data_received: 0,
                },
                HashMap::new(),
            );
        }
    };

fn validate_ecosystem_version(eco: &str, ver: &str) -> Result<(), String> {
    match eco.to_ascii_lowercase().as_str() {
        "crates.io" | "npm" => semver::Version::parse(ver)
            .map(|_| ())
            .map_err(|e| format!("versión semver inválida '{}': {}", ver, e)),
        "go" => {
            let rest = ver
                .strip_prefix('v')
                .ok_or_else(|| format!("versión Go '{}' debe iniciar con 'v'", ver))?;
            semver::Version::parse(rest)
                .map(|_| ())
                .map_err(|e| format!("versión Go inválida '{}': {}", ver, e))
        }
        _ => Err(format!("ecosistema no soportado en bundle: '{}'", eco)),
    }
}

    let mut out: HashMap<usize, Vec<RawAdvisory>> = HashMap::new();
    for (adv_idx, adv) in advisories.iter().enumerate() {
        let Some(eco) = adv
            .get("ecosystem")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            return (
                SourceResultEntry {
                    source: "offline_bundle".to_string(),
                    source_status: "INCONCLUSIVE".to_string(),
                    dataset_id_or_version: Some(dataset_id),
                    source_updated_at,
                    checked_at: Some(checked_at),
                    error_or_limitation: Some(format!(
                        "Bundle offline inválido en advisories[{}]: falta 'ecosystem' string no vacío",
                        adv_idx
                    )),
                    data_received: 0,
                },
                HashMap::new(),
            );
        };
        if !matches!(eco.to_ascii_lowercase().as_str(), "crates.io" | "npm" | "go") {
            return (
                SourceResultEntry {
                    source: "offline_bundle".to_string(),
                    source_status: "INCONCLUSIVE".to_string(),
                    dataset_id_or_version: Some(dataset_id),
                    source_updated_at,
                    checked_at: Some(checked_at),
                    error_or_limitation: Some(format!(
                        "Bundle offline inválido en advisories[{}]: ecosistema no reconocido '{}'",
                        adv_idx, eco
                    )),
                    data_received: 0,
                },
                HashMap::new(),
            );
        }
        let Some(pkg) = adv
            .get("package")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            return (
                SourceResultEntry {
                    source: "offline_bundle".to_string(),
                    source_status: "INCONCLUSIVE".to_string(),
                    dataset_id_or_version: Some(dataset_id),
                    source_updated_at,
                    checked_at: Some(checked_at),
                    error_or_limitation: Some(format!(
                        "Bundle offline inválido en advisories[{}]: falta 'package' string no vacío",
                        adv_idx
                    )),
                    data_received: 0,
                },
                HashMap::new(),
            );
        };
        let Some(aff_arr) = adv.get("affected_versions").and_then(|v| v.as_array()) else {
            return (
                SourceResultEntry {
                    source: "offline_bundle".to_string(),
                    source_status: "INCONCLUSIVE".to_string(),
                    dataset_id_or_version: Some(dataset_id),
                    source_updated_at,
                    checked_at: Some(checked_at),
                    error_or_limitation: Some(format!(
                        "Bundle offline inválido en advisories[{}]: falta arreglo 'affected_versions'",
                        adv_idx
                    )),
                    data_received: 0,
                },
                HashMap::new(),
            );
        };
        let mut affected_versions = Vec::with_capacity(aff_arr.len());
        for av in aff_arr {
            let Some(avs) = av.as_str().map(str::trim).filter(|s| !s.is_empty()) else {
                return (
                    SourceResultEntry {
                        source: "offline_bundle".to_string(),
                        source_status: "INCONCLUSIVE".to_string(),
                        dataset_id_or_version: Some(dataset_id),
                        source_updated_at,
                        checked_at: Some(checked_at),
                        error_or_limitation: Some(format!(
                            "Bundle offline inválido en advisories[{}]: 'affected_versions' contiene elemento inválido",
                            adv_idx
                        )),
                        data_received: 0,
                    },
                    HashMap::new(),
                );
            };
            if let Err(err) = validate_ecosystem_version(eco, avs) {
                return (
                    SourceResultEntry {
                        source: "offline_bundle".to_string(),
                        source_status: "INCONCLUSIVE".to_string(),
                        dataset_id_or_version: Some(dataset_id),
                        source_updated_at,
                        checked_at: Some(checked_at),
                        error_or_limitation: Some(format!(
                            "Bundle offline inválido en advisories[{}]: 'affected_versions' ({})",
                            adv_idx, err
                        )),
                        data_received: 0,
                    },
                    HashMap::new(),
                );
            }
            affected_versions.push(avs);
        }
        if affected_versions.is_empty() {
            return (
                SourceResultEntry {
                    source: "offline_bundle".to_string(),
                    source_status: "INCONCLUSIVE".to_string(),
                    dataset_id_or_version: Some(dataset_id),
                    source_updated_at,
                    checked_at: Some(checked_at),
                    error_or_limitation: Some(format!(
                        "Bundle offline inválido en advisories[{}]: 'affected_versions' no puede estar vacío",
                        adv_idx
                    )),
                    data_received: 0,
                },
                HashMap::new(),
            );
        }
        let Some(adv_id) = adv
            .get("advisory_id")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
        else {
            return (
                SourceResultEntry {
                    source: "offline_bundle".to_string(),
                    source_status: "INCONCLUSIVE".to_string(),
                    dataset_id_or_version: Some(dataset_id),
                    source_updated_at,
                    checked_at: Some(checked_at),
                    error_or_limitation: Some(format!(
                        "Bundle offline inválido en advisories[{}]: falta 'advisory_id' string no vacío",
                        adv_idx
                    )),
                    data_received: 0,
                },
                HashMap::new(),
            );
        };
        let Some(adv_kind) = adv
            .get("advisory_kind")
            .and_then(|v| v.as_str())
            .filter(|k| {
                matches!(
                    *k,
                    "vulnerability"
                        | "unsound"
                        | "potentially_vulnerable"
                        | "unmaintained"
                        | "deprecated"
                )
            })
            .map(|s| s.to_string())
        else {
            return (
                SourceResultEntry {
                    source: "offline_bundle".to_string(),
                    source_status: "INCONCLUSIVE".to_string(),
                    dataset_id_or_version: Some(dataset_id),
                    source_updated_at,
                    checked_at: Some(checked_at),
                    error_or_limitation: Some(format!(
                        "Bundle offline inválido en advisories[{}]: 'advisory_kind' ausente o no permitido",
                        adv_idx
                    )),
                    data_received: 0,
                },
                HashMap::new(),
            );
        };

        let (patched_versions, patch_info_unknown) = match adv.get("patched_versions") {
            None | Some(Value::Null) => (Vec::new(), true),
            Some(Value::Array(arr)) => {
                let mut pv = Vec::with_capacity(arr.len());
                for item in arr {
                    let Some(s) = item.as_str().map(str::trim).filter(|s| !s.is_empty()) else {
                        return (
                            SourceResultEntry {
                                source: "offline_bundle".to_string(),
                                source_status: "INCONCLUSIVE".to_string(),
                                dataset_id_or_version: Some(dataset_id),
                                source_updated_at,
                                checked_at: Some(checked_at),
                                error_or_limitation: Some(format!(
                                    "Bundle offline inválido en advisories[{}]: 'patched_versions' contiene elemento inválido",
                                    adv_idx
                                )),
                                data_received: 0,
                            },
                            HashMap::new(),
                        );
                    };
                    if let Err(err) = validate_ecosystem_version(eco, s) {
                        return (
                            SourceResultEntry {
                                source: "offline_bundle".to_string(),
                                source_status: "INCONCLUSIVE".to_string(),
                                dataset_id_or_version: Some(dataset_id),
                                source_updated_at,
                                checked_at: Some(checked_at),
                                error_or_limitation: Some(format!(
                                    "Bundle offline inválido en advisories[{}]: 'patched_versions' ({})",
                                    adv_idx, err
                                )),
                                data_received: 0,
                            },
                            HashMap::new(),
                        );
                    }
                    pv.push(s.to_string());
                }
                (pv, false)
            }
            Some(_) => {
                return (
                    SourceResultEntry {
                        source: "offline_bundle".to_string(),
                        source_status: "INCONCLUSIVE".to_string(),
                        dataset_id_or_version: Some(dataset_id),
                        source_updated_at,
                        checked_at: Some(checked_at),
                        error_or_limitation: Some(format!(
                            "Bundle offline inválido en advisories[{}]: 'patched_versions' debe ser arreglo",
                            adv_idx
                        )),
                        data_received: 0,
                    },
                    HashMap::new(),
                );
            }
        };

        let aliases: Vec<String> = match adv.get("aliases") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(arr)) => {
                let mut out_aliases = Vec::with_capacity(arr.len());
                for item in arr {
                    let Some(s) = item.as_str().map(str::trim).filter(|s| !s.is_empty()) else {
                        return (
                            SourceResultEntry {
                                source: "offline_bundle".to_string(),
                                source_status: "INCONCLUSIVE".to_string(),
                                dataset_id_or_version: Some(dataset_id),
                                source_updated_at,
                                checked_at: Some(checked_at),
                                error_or_limitation: Some(format!(
                                    "Bundle offline inválido en advisories[{}]: 'aliases' contiene elemento no string o vacío",
                                    adv_idx
                                )),
                                data_received: 0,
                            },
                            HashMap::new(),
                        );
                    };
                    out_aliases.push(s.to_string());
                }
                out_aliases
            }
            Some(_) => {
                return (
                    SourceResultEntry {
                        source: "offline_bundle".to_string(),
                        source_status: "INCONCLUSIVE".to_string(),
                        dataset_id_or_version: Some(dataset_id),
                        source_updated_at,
                        checked_at: Some(checked_at),
                        error_or_limitation: Some(format!(
                            "Bundle offline inválido en advisories[{}]: 'aliases' debe ser arreglo",
                            adv_idx
                        )),
                        data_received: 0,
                    },
                    HashMap::new(),
                );
            }
        };

        let advisory_urls: Vec<String> = match adv.get("advisory_urls") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(arr)) => {
                let mut out_urls = Vec::with_capacity(arr.len());
                for item in arr {
                    let Some(s) = item
                        .as_str()
                        .map(str::trim)
                        .filter(|s| s.starts_with("http://") || s.starts_with("https://"))
                    else {
                        return (
                            SourceResultEntry {
                                source: "offline_bundle".to_string(),
                                source_status: "INCONCLUSIVE".to_string(),
                                dataset_id_or_version: Some(dataset_id),
                                source_updated_at,
                                checked_at: Some(checked_at),
                                error_or_limitation: Some(format!(
                                    "Bundle offline inválido en advisories[{}]: 'advisory_urls' debe contener URLs http:// o https://",
                                    adv_idx
                                )),
                                data_received: 0,
                            },
                            HashMap::new(),
                        );
                    };
                    out_urls.push(s.to_string());
                }
                out_urls
            }
            Some(_) => {
                return (
                    SourceResultEntry {
                        source: "offline_bundle".to_string(),
                        source_status: "INCONCLUSIVE".to_string(),
                        dataset_id_or_version: Some(dataset_id),
                        source_updated_at,
                        checked_at: Some(checked_at),
                        error_or_limitation: Some(format!(
                            "Bundle offline inválido en advisories[{}]: 'advisory_urls' debe ser arreglo",
                            adv_idx
                        )),
                        data_received: 0,
                    },
                    HashMap::new(),
                );
            }
        };

        for (idx, d) in deps.iter().enumerate() {
            let Some(ref rver) = d.resolved_version else {
                continue;
            };
            if d.ecosystem.eq_ignore_ascii_case(eco)
                && d.name == pkg
                && affected_versions.iter().any(|v| *v == rver.as_str())
            {
                out.entry(idx).or_default().push(RawAdvisory {
                    evidence_source: "offline_bundle".to_string(),
                    source: "offline_bundle".to_string(),
                    advisory_id: adv_id.clone(),
                    aliases: aliases.clone(),
                    advisory_kind: adv_kind.clone(),
                    dataset_id_or_version: Some(dataset_id.clone()),
                    source_updated_at: source_updated_at.clone(),
                    checked_at: checked_at.clone(),
                    advisory_urls: advisory_urls.clone(),
                    limitations: vec![],
                    affected_range: Some(affected_versions.join(", ")),
                    patched_versions: patched_versions.clone(),
                    cvss_vector: None,
                    cvss_score: None,
                    patch_info_unknown,
                });
            }
        }
    }

    (
        SourceResultEntry {
            source: "offline_bundle".to_string(),
            source_status: "VERIFIED_COMPLETE".to_string(),
            dataset_id_or_version: Some(dataset_id),
            source_updated_at,
            checked_at: Some(checked_at),
            error_or_limitation: None,
            data_received: advisories.len(),
        },
        out,
    )
}

fn query_cisa_kev(
    agent: &ureq::Agent,
    url: &str,
    max_bytes: usize,
) -> (SourceResultEntry, HashMap<String, Value>) {
    let checked_at = now_rfc3339();
    match http_get_json(agent, url, max_bytes) {
        Ok(val) => {
            let Some(vulns) = val.get("vulnerabilities").and_then(|v| v.as_array()) else {
                return (
                    SourceResultEntry {
                        source: "cisa_kev".to_string(),
                        source_status: "INCONCLUSIVE".to_string(),
                        dataset_id_or_version: val
                            .get("catalogVersion")
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string()),
                        source_updated_at: val
                            .get("dateReleased")
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string()),
                        checked_at: Some(checked_at),
                        error_or_limitation: Some(
                            "Respuesta CISA KEV sin arreglo obligatorio 'vulnerabilities'"
                                .to_string(),
                        ),
                        data_received: 0,
                    },
                    HashMap::new(),
                );
            };

            let version = val
                .get("catalogVersion")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let updated = val
                .get("dateReleased")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let mut map = HashMap::new();
            let mut invalid_entries = 0usize;
            for item in vulns {
                if let Some(cve) = item
                    .get("cveID")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.trim().is_empty())
                {
                    map.insert(cve.to_string(), item.clone());
                } else {
                    invalid_entries += 1;
                }
            }
            let (status, err) = if invalid_entries > 0 {
                (
                    "INCONCLUSIVE".to_string(),
                    Some(format!(
                        "CISA KEV contiene {} entradas sin 'cveID' válido",
                        invalid_entries
                    )),
                )
            } else {
                ("VERIFIED_COMPLETE".to_string(), None)
            };
            (
                SourceResultEntry {
                    source: "cisa_kev".to_string(),
                    source_status: status,
                    dataset_id_or_version: version,
                    source_updated_at: updated,
                    checked_at: Some(checked_at),
                    error_or_limitation: err,
                    data_received: vulns.len(),
                },
                map,
            )
        }
        Err(e) => (
            SourceResultEntry {
                source: "cisa_kev".to_string(),
                source_status: "INCONCLUSIVE".to_string(),
                dataset_id_or_version: None,
                source_updated_at: None,
                checked_at: Some(checked_at),
                error_or_limitation: Some(e),
                data_received: 0,
            },
            HashMap::new(),
        ),
    }
}

fn parse_unit_interval_f64(val: Option<&Value>) -> Result<f64, String> {
    let v = val.ok_or_else(|| "campo numérico ausente".to_string())?;
    let num = v
        .as_f64()
        .or_else(|| v.as_str().and_then(|s| s.trim().parse::<f64>().ok()))
        .ok_or_else(|| format!("valor numérico inválido: {}", v))?;
    if !num.is_finite() || !(0.0..=1.0).contains(&num) {
        return Err(format!("valor EPSS fuera de rango [0.0, 1.0]: {}", num));
    }
    Ok(num)
}

type EpssScorePair = (Option<f64>, Option<f64>);

fn query_epss(
    agent: &ureq::Agent,
    base_url: &str,
    cves: &BTreeSet<String>,
    max_bytes: usize,
) -> (SourceResultEntry, HashMap<String, EpssScorePair>) {
    if cves.is_empty() {
        return (
            SourceResultEntry {
                source: "epss".to_string(),
                source_status: "NOT_QUERIED".to_string(),
                dataset_id_or_version: None,
                source_updated_at: None,
                checked_at: None,
                error_or_limitation: Some(
                    "Sin identificadores CVE para consultar en EPSS".to_string(),
                ),
                data_received: 0,
            },
            HashMap::new(),
        );
    }

    let checked_at = now_rfc3339();
    let cve_list: Vec<String> = cves.iter().cloned().collect();
    let mut map = HashMap::new();
    let mut total_rows = 0usize;
    let mut dataset_ver = None;
    let mut missing_cves: Vec<String> = Vec::new();

    for chunk in cve_list.chunks(50) {
        let sep = if base_url.contains('?') { '&' } else { '?' };
        let url = format!("{}{}cve={}", base_url, sep, chunk.join(","));
        let chunk_expected: BTreeSet<&str> = chunk.iter().map(|s| s.as_str()).collect();
        let mut chunk_seen: BTreeSet<String> = BTreeSet::new();
        match http_get_json(agent, &url, max_bytes) {
            Ok(val) => {
                let Some(data) = val.get("data").and_then(|v| v.as_array()) else {
                    return (
                        SourceResultEntry {
                            source: "epss".to_string(),
                            source_status: "INCONCLUSIVE".to_string(),
                            dataset_id_or_version: dataset_ver,
                            source_updated_at: None,
                            checked_at: Some(checked_at),
                            error_or_limitation: Some(
                                "Respuesta EPSS sin arreglo obligatorio 'data'".to_string(),
                            ),
                            data_received: total_rows,
                        },
                        map,
                    );
                };
                if dataset_ver.is_none() {
                    dataset_ver = val
                        .get("model_version")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string());
                }
                total_rows += data.len();
                for row in data {
                    let Some(cve) = row
                        .get("cve")
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    else {
                        return (
                            SourceResultEntry {
                                source: "epss".to_string(),
                                source_status: "INCONCLUSIVE".to_string(),
                                dataset_id_or_version: dataset_ver,
                                source_updated_at: None,
                                checked_at: Some(checked_at),
                                error_or_limitation: Some(
                                    "Respuesta EPSS contiene fila sin 'cve' válido".to_string(),
                                ),
                                data_received: total_rows,
                            },
                            map,
                        );
                    };
                    if !chunk_expected.contains(cve) {
                        return (
                            SourceResultEntry {
                                source: "epss".to_string(),
                                source_status: "INCONCLUSIVE".to_string(),
                                dataset_id_or_version: dataset_ver,
                                source_updated_at: None,
                                checked_at: Some(checked_at),
                                error_or_limitation: Some(format!(
                                    "Respuesta EPSS contiene CVE inesperado: {}",
                                    cve
                                )),
                                data_received: total_rows,
                            },
                            map,
                        );
                    }
                    if !chunk_seen.insert(cve.to_string()) {
                        return (
                            SourceResultEntry {
                                source: "epss".to_string(),
                                source_status: "INCONCLUSIVE".to_string(),
                                dataset_id_or_version: dataset_ver,
                                source_updated_at: None,
                                checked_at: Some(checked_at),
                                error_or_limitation: Some(format!(
                                    "Respuesta EPSS contiene CVE duplicado: {}",
                                    cve
                                )),
                                data_received: total_rows,
                            },
                            map,
                        );
                    }
                    let epss = match parse_unit_interval_f64(row.get("epss")) {
                        Ok(n) => n,
                        Err(err) => {
                            return (
                                SourceResultEntry {
                                    source: "epss".to_string(),
                                    source_status: "INCONCLUSIVE".to_string(),
                                    dataset_id_or_version: dataset_ver,
                                    source_updated_at: None,
                                    checked_at: Some(checked_at),
                                    error_or_limitation: Some(format!(
                                        "EPSS inválido para {}: {}",
                                        cve, err
                                    )),
                                    data_received: total_rows,
                                },
                                map,
                            );
                        }
                    };
                    let pct = match parse_unit_interval_f64(row.get("percentile")) {
                        Ok(n) => n,
                        Err(err) => {
                            return (
                                SourceResultEntry {
                                    source: "epss".to_string(),
                                    source_status: "INCONCLUSIVE".to_string(),
                                    dataset_id_or_version: dataset_ver,
                                    source_updated_at: None,
                                    checked_at: Some(checked_at),
                                    error_or_limitation: Some(format!(
                                        "Percentile EPSS inválido para {}: {}",
                                        cve, err
                                    )),
                                    data_received: total_rows,
                                },
                                map,
                            );
                        }
                    };
                    map.insert(cve.to_string(), (Some(epss), Some(pct)));
                }
                for &req_cve in &chunk_expected {
                    if !chunk_seen.contains(req_cve) {
                        missing_cves.push(req_cve.to_string());
                    }
                }
            }
            Err(e) => {
                return (
                    SourceResultEntry {
                        source: "epss".to_string(),
                        source_status: "INCONCLUSIVE".to_string(),
                        dataset_id_or_version: dataset_ver,
                        source_updated_at: None,
                        checked_at: Some(checked_at),
                        error_or_limitation: Some(e),
                        data_received: total_rows,
                    },
                    map,
                );
            }
        }
    }

    if !missing_cves.is_empty() {
        return (
            SourceResultEntry {
                source: "epss".to_string(),
                source_status: "INCONCLUSIVE".to_string(),
                dataset_id_or_version: dataset_ver.or_else(|| Some("first.org/epss".to_string())),
                source_updated_at: None,
                checked_at: Some(checked_at),
                error_or_limitation: Some(format!(
                    "Cobertura EPSS parcial; CVEs sin respuesta: {}",
                    missing_cves.join(", ")
                )),
                data_received: total_rows,
            },
            map,
        );
    }

    (
        SourceResultEntry {
            source: "epss".to_string(),
            source_status: "VERIFIED_COMPLETE".to_string(),
            dataset_id_or_version: dataset_ver.or_else(|| Some("first.org/epss".to_string())),
            source_updated_at: None,
            checked_at: Some(checked_at),
            error_or_limitation: None,
            data_received: total_rows,
        },
        map,
    )
}

pub fn handle_dependency_audit(args: &Value) -> Result<ToolEnvelope, String> {
    if args.get("source_urls").is_some() {
        return Err(
            "El parámetro 'source_urls' no está permitido en la interfaz pública de dependency_audit (protección SSRF)"
                .to_string(),
        );
    }
    run_dependency_audit(args, DEFAULT_OSV_URL, DEFAULT_KEV_URL, DEFAULT_EPSS_URL)
}

pub fn handle_dependency_audit_with_urls_for_test(
    args: &Value,
    osv_url: Option<&str>,
    kev_url: Option<&str>,
    epss_url: Option<&str>,
) -> Result<ToolEnvelope, String> {
    run_dependency_audit(
        args,
        osv_url.unwrap_or(DEFAULT_OSV_URL),
        kev_url.unwrap_or(DEFAULT_KEV_URL),
        epss_url.unwrap_or(DEFAULT_EPSS_URL),
    )
}

fn run_dependency_audit(
    args: &Value,
    osv_url: &str,
    kev_url: &str,
    epss_url: &str,
) -> Result<ToolEnvelope, String> {
    let repo_path_str = args
        .get("repo_path")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Missing required string argument 'repo_path'".to_string())?;

    let profile = load_profile_for_repo(Path::new(repo_path_str))?;
    let repo_root = Path::new(&profile.repo_path);
    let git_ref = current_git_ref(repo_root);

    let bundle_path = args.get("advisory_bundle_path").and_then(|v| v.as_str());
    let bundle_sha = args.get("advisory_bundle_sha256").and_then(|v| v.as_str());
    let timeout_ms = args
        .get("timeout_ms")
        .and_then(|v| v.as_u64())
        .unwrap_or(DEFAULT_TIMEOUT_MS)
        .clamp(1, MAX_TIMEOUT_MS);
    let max_response_bytes = args
        .get("max_response_bytes")
        .and_then(|v| v.as_u64())
        .map(|n| n.min(MAX_RESPONSE_BYTES_CAP as u64) as usize)
        .unwrap_or(DEFAULT_MAX_RESPONSE_BYTES)
        .clamp(1024, MAX_RESPONSE_BYTES_CAP);

    let sources_requested: Vec<String> = if let Some(raw_sources) = args.get("sources") {
        let Some(arr) = raw_sources.as_array() else {
            return Err("El parámetro 'sources' debe ser un arreglo de cadenas".to_string());
        };
        let mut seen = HashSet::new();
        let mut deduped = Vec::new();
        for item in arr {
            let Some(s) = item.as_str() else {
                return Err(format!(
                    "Elemento inválido en 'sources': se esperaba string, se recibió {}",
                    item
                ));
            };
            if !matches!(s, "osv" | "cisa_kev" | "epss" | "offline_bundle") {
                return Err(format!("Unsupported advisory source: {}", s));
            }
            if seen.insert(s.to_string()) {
                deduped.push(s.to_string());
            }
        }
        deduped
    } else if bundle_path.is_some() {
        vec!["offline_bundle".to_string()]
    } else {
        vec![
            "osv".to_string(),
            "cisa_kev".to_string(),
            "epss".to_string(),
        ]
    };

    let (inventory, mut warnings) = compute_dependency_inventory_with_profile(repo_root, Some(&profile));
    let agent = build_ureq_agent(timeout_ms);

    let mut source_results_map: BTreeMap<String, SourceResultEntry> = BTreeMap::new();
    let mut raw_by_dep: HashMap<usize, Vec<RawAdvisory>> = HashMap::new();

    if sources_requested.iter().any(|s| s == "osv") {
        let (sr, found) =
            query_osv_source(&agent, osv_url, &inventory.dependencies, max_response_bytes);
        if let Some(ref err) = sr.error_or_limitation {
            warnings.push(format!("osv: {}", err));
        }
        for (idx, advs) in found {
            raw_by_dep.entry(idx).or_default().extend(advs);
        }
        source_results_map.insert("osv".to_string(), sr);
    }

    if sources_requested.iter().any(|s| s == "offline_bundle") {
        if let Some(bp) = bundle_path {
            let (sr, found) = query_offline_bundle(
                repo_root,
                bp,
                bundle_sha,
                max_response_bytes,
                &inventory.dependencies,
            );
            if let Some(ref err) = sr.error_or_limitation {
                warnings.push(format!("offline_bundle: {}", err));
            }
            for (idx, advs) in found {
                raw_by_dep.entry(idx).or_default().extend(advs);
            }
            source_results_map.insert("offline_bundle".to_string(), sr);
        } else {
            let sr = SourceResultEntry {
                source: "offline_bundle".to_string(),
                source_status: "INCONCLUSIVE".to_string(),
                dataset_id_or_version: None,
                source_updated_at: None,
                checked_at: Some(now_rfc3339()),
                error_or_limitation: Some("Falta parámetro 'advisory_bundle_path'".to_string()),
                data_received: 0,
            };
            warnings.push("offline_bundle: Falta parámetro 'advisory_bundle_path'".to_string());
            source_results_map.insert("offline_bundle".to_string(), sr);
        }
    }

    let mut kev_map: HashMap<String, Value> = HashMap::new();
    if sources_requested.iter().any(|s| s == "cisa_kev") {
        let (sr, map) = query_cisa_kev(&agent, kev_url, max_response_bytes);
        if let Some(ref err) = sr.error_or_limitation {
            warnings.push(format!("cisa_kev: {}", err));
        }
        kev_map = map;
        source_results_map.insert("cisa_kev".to_string(), sr);
    }

    let mut epss_map: HashMap<String, (Option<f64>, Option<f64>)> = HashMap::new();
    if sources_requested.iter().any(|s| s == "epss") {
        let mut cves = BTreeSet::new();
        for advs in raw_by_dep.values() {
            for adv in advs {
                if adv.advisory_id.starts_with("CVE-") {
                    cves.insert(adv.advisory_id.clone());
                }
                for al in &adv.aliases {
                    if al.starts_with("CVE-") {
                        cves.insert(al.clone());
                    }
                }
            }
        }
        let (sr, map) = query_epss(&agent, epss_url, &cves, max_response_bytes);
        if let Some(ref err) = sr.error_or_limitation {
            warnings.push(format!("epss: {}", err));
        }
        epss_map = map;
        source_results_map.insert("epss".to_string(), sr);
    }

    let mut source_results = Vec::with_capacity(4);
    for src_name in ["osv", "cisa_kev", "epss", "offline_bundle"] {
        if let Some(entry) = source_results_map.remove(src_name) {
            source_results.push(entry);
        } else {
            source_results.push(SourceResultEntry {
                source: src_name.to_string(),
                source_status: "NOT_QUERIED".to_string(),
                dataset_id_or_version: None,
                source_updated_at: None,
                checked_at: None,
                error_or_limitation: None,
                data_received: 0,
            });
        }
    }

    let sources_completed: Vec<String> = source_results
        .iter()
        .filter(|s| s.source_status == "VERIFIED_COMPLETE")
        .map(|s| s.source.clone())
        .collect();

    let primary_completed = sources_completed
        .iter()
        .any(|s| s == "osv" || s == "offline_bundle");

    let query_status = if sources_requested.is_empty() {
        "NOT_QUERIED".to_string()
    } else if sources_completed.len() == sources_requested.len() {
        "VERIFIED_COMPLETE".to_string()
    } else if !sources_completed.is_empty() && primary_completed {
        "PARTIAL_COVERAGE".to_string()
    } else {
        "INCONCLUSIVE".to_string()
    };

    let mut packages = Vec::with_capacity(inventory.dependencies.len());
    for (idx, dep) in inventory.dependencies.into_iter().enumerate() {
        let raws = raw_by_dep.remove(&idx).unwrap_or_default();
        let mut findings: Vec<AuditFinding> = Vec::with_capacity(raws.len());
        let mut has_vuln = false;
        let mut has_unsound = false;
        let mut has_potential = false;
        let mut has_unmaintained = false;
        let mut has_deprecated = dep.deprecated.is_some();
        let mut has_patch = false;
        let mut any_patch_unknown = false;

        for raw in raws {
            match raw.advisory_kind.as_str() {
                "vulnerability" => has_vuln = true,
                "unsound" => has_unsound = true,
                "potentially_vulnerable" => has_potential = true,
                "unmaintained" => has_unmaintained = true,
                "deprecated" => has_deprecated = true,
                _ => has_vuln = true,
            }
            if !raw.patched_versions.is_empty() {
                has_patch = true;
            } else if raw.patch_info_unknown {
                any_patch_unknown = true;
            }
            let cve_keys: Vec<String> = std::iter::once(raw.advisory_id.clone())
                .chain(raw.aliases.clone())
                .filter(|id| id.starts_with("CVE-"))
                .collect();
            let in_kev = cve_keys.iter().any(|c| kev_map.contains_key(c));
            let epss = cve_keys.iter().find_map(|c| epss_map.get(c).copied());

            findings.push(AuditFinding {
                evidence_source: raw.evidence_source,
                source: raw.source,
                advisory_id: raw.advisory_id,
                aliases: raw.aliases,
                advisory_kind: raw.advisory_kind,
                dataset_id_or_version: raw.dataset_id_or_version,
                source_updated_at: raw.source_updated_at,
                checked_at: raw.checked_at,
                query_result: "match".to_string(),
                advisory_urls: raw.advisory_urls,
                limitations: raw.limitations,
                affected_range: raw.affected_range,
                patched_versions: if raw.patched_versions.is_empty() {
                    None
                } else {
                    Some(raw.patched_versions)
                },
                cvss_vector: raw.cvss_vector,
                cvss_score: raw.cvss_score,
                epss_score: epss.and_then(|(e, _)| e),
                epss_percentile: epss.and_then(|(_, p)| p),
                cisa_kev: in_kev,
            });
        }

        let vuln_status = if has_vuln {
            "VULNERABLE"
        } else if has_unsound {
            "UNSOUND"
        } else if has_potential {
            "POTENTIALLY_VULNERABLE"
        } else if has_unmaintained {
            "UNMAINTAINED"
        } else if has_deprecated {
            "DEPRECATED"
        } else if primary_completed && dep.resolved_version.is_some() {
            "NO_KNOWN_ADVISORY"
        } else {
            "UNKNOWN"
        };

        let fix_status = match vuln_status {
            "VULNERABLE" | "UNSOUND" | "POTENTIALLY_VULNERABLE" | "UNMAINTAINED" => {
                if has_patch {
                    "PATCH_AVAILABLE"
                } else if any_patch_unknown {
                    "UNKNOWN"
                } else {
                    "NO_PATCH_PUBLISHED"
                }
            }
            "DEPRECATED" => "NOT_APPLICABLE",
            "NO_KNOWN_ADVISORY" if query_status == "VERIFIED_COMPLETE" => "NOT_APPLICABLE",
            _ => "UNKNOWN",
        };

        packages.push(AuditedPackageReport {
            ecosystem: dep.ecosystem,
            name: dep.name,
            resolved_version: dep.resolved_version,
            declared_requirement: dep.declared_requirement,
            dependency_kind: dep.dependency_kind,
            source_file: dep.source_file,
            line_start: dep.line_start,
            line_end: dep.line_end,
            lockfile_inventory_status: dep.lockfile_inventory_status,
            usage_reachability_status: dep.usage_reachability_status,
            usage_sites: dep.usage_sites,
            dependency_edges: dep.dependency_edges,
            vulnerability_status: vuln_status.to_string(),
            fix_status: fix_status.to_string(),
            query_status: query_status.clone(),
            findings,
        });
    }

    let mut coverage_matrix: Vec<CoverageMatrixEntry> = Vec::new();
    let mut statuses_by_eco: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for u in &inventory.manifest_units {
        statuses_by_eco
            .entry(u.ecosystem.clone())
            .or_default()
            .insert(u.lockfile_inventory_status.clone());
    }
    for (eco, statuses) in statuses_by_eco {
        let agg_status = if statuses.len() == 1 {
            statuses.into_iter().next().unwrap()
        } else {
            "partial_manifest_only".to_string()
        };
        coverage_matrix.push(CoverageMatrixEntry {
            layer: eco,
            status: agg_status,
            details: "Inventario extraído desde lockfiles/manifiestos de aplicación.".to_string(),
        });
    }
    coverage_matrix.push(CoverageMatrixEntry {
        layer: "os_packages".to_string(),
        status: "NOT_APPLICABLE".to_string(),
        details: "Paquetes del sistema operativo no examinados en Etapa 4B.".to_string(),
    });
    coverage_matrix.push(CoverageMatrixEntry {
        layer: "container_base_image".to_string(),
        status: "NOT_APPLICABLE".to_string(),
        details: "Imágenes base de contenedor no examinadas en Etapa 4B.".to_string(),
    });
    coverage_matrix.push(CoverageMatrixEntry {
        layer: "tree_sitter_c_grammars".to_string(),
        status: "INCONCLUSIVE".to_string(),
        details: "Gramáticas C/C++ nativas enlazadas vía FFI no auditadas por lockfiles.".to_string(),
    });

    let report = DependencyAuditReport {
        lockfile_inventory_status: inventory.lockfile_inventory_status,
        query_status,
        sources_requested,
        sources_completed,
        source_results,
        packages,
        coverage_matrix,
    };

    let first_finding_pkg = report
        .packages
        .iter()
        .find(|p| !p.findings.is_empty());
    let next_steps = if let Some(pkg) = first_finding_pkg {
        vec![NextStep {
            tool: "spec_record".into(),
            reason: "Opcional: si decides persistir un hallazgo confirmado, regístralo anclado al lockfile con su advisory_id y checked_at.".into(),
            suggested_args: json!({
                "repo_path": profile.repo_path,
                "spec_type": "failure_mode",
                "symbol_identity": format!("{}::{}", pkg.source_file, pkg.name),
                "status": "analyzed",
                "trigger": "...",
                "failure_behavior": "...",
                "recovery_status": "none_observed",
                "severity": "medium",
                "evidence": [{
                    "file_path": pkg.source_file,
                    "line_start": pkg.line_start,
                    "line_end": pkg.line_end,
                    "summary": "..."
                }]
            }),
        }]
    } else {
        vec![NextStep {
            tool: "spec_query".into(),
            reason: "Consulta especificaciones existentes o registra hallazgos si decides persistir alguno.".into(),
            suggested_args: json!({
                "repo_path": profile.repo_path,
                "entity_type": "all"
            }),
        }]
    };

    Ok(ToolEnvelope {
        ok: true,
        tool: "dependency_audit".into(),
        project_id: profile.project_id,
        git_ref,
        data: serde_json::to_value(&report).unwrap_or(json!({})),
        next_steps,
        warnings,
    })
}
