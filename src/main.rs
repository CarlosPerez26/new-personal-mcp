use clap::{Parser, Subcommand};
use new_personal_mcp::engine::dispatch_tool;
use new_personal_mcp::mcp::{run_http, run_stdio};
use serde_json::{json, Value};
use std::process;

#[derive(Parser)]
#[command(
    name = "new-personal-mcp",
    version,
    about = "Motor MCP en Rust con soporte stdio, Streamable HTTP y CLI --json"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Inicia el servidor MCP
    Serve {
        /// Transporte stdio (JSON-RPC 2.0 por stdin/stdout)
        #[arg(long)]
        stdio: bool,
        /// Dirección de escucha para Streamable HTTP (ej. 0.0.0.0:8080)
        #[arg(long)]
        http: Option<String>,
    },
    /// Ejecuta directamente una herramienta del motor con salida JSON
    Call {
        /// Nombre de la herramienta (profile_init, context_resume, panoramic_scan, inspect_blocks, record_claim, twin_sync, expand_context, resolve_discrepancy, spec_record, spec_query, dependency_inventory, dependency_audit)
        tool: String,
        /// Argumentos en JSON (por defecto '{}')
        #[arg(default_value = "{}")]
        args_json: String,
    },
}

fn main() {
    let cli = Cli::parse();

    let result = match cli.command {
        Commands::Serve { stdio, http } => {
            if let Some(addr) = http {
                run_http(&addr)
            } else if stdio {
                run_stdio()
            } else {
                // Default to stdio for standard MCP client invocation
                run_stdio()
            }
        }
        Commands::Call { tool, args_json } => {
            let parsed: Value = match serde_json::from_str(&args_json) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!(
                        "{}",
                        json!({ "ok": false, "error": format!("Invalid JSON args: {}", e) })
                    );
                    process::exit(1);
                }
            };
            match dispatch_tool(&tool, &parsed) {
                Ok(env) => {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&env).unwrap_or_else(|_| "{}".into())
                    );
                    Ok(())
                }
                Err(e) => {
                    println!("{}", json!({ "ok": false, "tool": tool, "error": e }));
                    process::exit(1);
                }
            }
        }
    };

    if let Err(err) = result {
        eprintln!("Error: {}", err);
        process::exit(1);
    }
}
