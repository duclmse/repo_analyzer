mod commands;
mod fingerprint;

use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "repo-analyzer", about = "Static analysis engine for JVM repositories")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Build or update the persistent index for a repository
    Index {
        /// Repository root to index
        #[arg(default_value = ".")]
        path: PathBuf,

        /// Path to the index database (default: <repo>/.repo-analyzer/index.db)
        #[arg(long)]
        db: Option<PathBuf>,

        /// Drop and rebuild the Tantivy search index from the DB
        #[arg(long)]
        rebuild_search_index: bool,
    },

    /// Print per-method metrics (uses index if present)
    Scan {
        /// Root directory to scan
        #[arg(default_value = ".")]
        path: PathBuf,

        /// Show only methods at or above this cyclomatic complexity
        #[arg(long, default_value_t = 0)]
        min_complexity: u32,

        /// Force re-parse even when an index exists
        #[arg(long)]
        fresh: bool,
    },

    /// Search for symbols by name (fuzzy or prefix)
    Search {
        /// Search query
        query: String,

        /// Repository root (used to locate the default index)
        #[arg(default_value = ".")]
        path: PathBuf,

        /// Path to the index database (default: <repo>/.repo-analyzer/index.db)
        #[arg(long)]
        db: Option<PathBuf>,

        /// Filter by kind: class, method, interface, enum
        #[arg(long)]
        kind: Option<String>,

        /// Maximum number of results
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },

    /// Show inheritance and call-graph relationships for a class
    Graph {
        /// Class name to query
        class_name: String,

        /// Repository root (used to locate the default index)
        #[arg(default_value = ".")]
        path: PathBuf,

        /// Path to the index database (default: <repo>/.repo-analyzer/index.db)
        #[arg(long)]
        db: Option<PathBuf>,

        /// Maximum depth of the graph (reserved for future use)
        #[arg(long, default_value_t = 1)]
        depth: u32,

        /// Output format: text (default) or dot
        #[arg(long, default_value = "text")]
        format: String,
    },

    /// Evaluate configured rules and emit diagnostics
    Check {
        /// Repository root to check
        #[arg(default_value = ".")]
        path: PathBuf,

        /// Path to the index database (default: <repo>/.repo-analyzer/index.db)
        #[arg(long)]
        db: Option<PathBuf>,

        /// Directory containing rule YAML files (default: <repo>/.repo-analyzer/rules)
        #[arg(long)]
        rules: Option<PathBuf>,

        /// Minimum severity to display: info | warning | error
        #[arg(long, default_value = "warning")]
        severity: String,
    },

    /// Export stored diagnostics (e.g. as SARIF)
    Export {
        /// Repository root (used to locate the default index)
        #[arg(default_value = ".")]
        path: PathBuf,

        /// Path to the index database (default: <repo>/.repo-analyzer/index.db)
        #[arg(long, default_value = "")]
        db: PathBuf,

        /// Output format: sarif
        #[arg(long, default_value = "sarif")]
        format: String,

        /// Output file (default: stdout)
        #[arg(long)]
        output: Option<PathBuf>,
    },
}

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::from_default_env()
                .add_directive(tracing::Level::WARN.into()),
        )
        .init();

    let cli = Cli::parse();
    let result: Result<(), Box<dyn std::error::Error>> = match cli.command {
        Command::Index { path, db, rebuild_search_index } => {
            let db_path = db.unwrap_or_else(|| {
                path.join(".repo-analyzer").join("index.db")
            });
            commands::index::run(&path, &db_path, rebuild_search_index)
                .map(|_| ())
                .map_err(Into::into)
        }
        Command::Scan { path, min_complexity, fresh } => {
            commands::scan::run(&path, min_complexity, fresh)
                .map_err(Into::into)
        }
        Command::Search { query, path, db, kind, limit } => {
            commands::search::run(&query, db.as_deref(), &path, kind.as_deref(), limit)
                .map_err(Into::into)
        }
        Command::Graph { class_name, path, db, depth, format } => {
            commands::graph::run(&class_name, db.as_deref(), &path, depth, &format)
                .map_err(Into::into)
        }
        Command::Check { path, db, rules, severity } => {
            let db_path = db.unwrap_or_else(|| path.join(".repo-analyzer").join("index.db"));
            match commands::check::run(&path, &db_path, rules.as_deref(), &severity) {
                Ok(clean) => {
                    if clean { Ok(()) } else { std::process::exit(1); }
                }
                Err(e) => Err(e.into()),
            }
        }
        Command::Export { path, db, format, output } => {
            commands::export::run(&db, &path, &format, output.as_deref())
                .map_err(Into::into)
        }
    };

    if let Err(e) = result {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
