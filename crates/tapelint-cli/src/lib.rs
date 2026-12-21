mod audit;
mod experiment;
mod lsp;
mod mcp;
mod offline;
mod scorecard;
mod watch;
use scorecard::{CardFormat, Report};

use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand, ValueEnum};
use ignore::WalkBuilder;
use rayon::prelude::*;
use serde_json::Value;
use tapelint_core::{
    BudgetTarget, LintReport, TapelintConfig, compute_reserve_budget, format_json_with_status,
    format_sarif, format_text, lint_document_with_config,
};
use tapelint_parsers::{SourceKind, fix_source, parse_file};
use tapelint_probe::{
    KeyOrderProbeReport, LoadProbeReport, ProbeConfig, StarvationProbeReport, run_all_probes,
    run_key_order_probe, run_load_probe, run_prefix_probe, run_starvation_probe,
};

#[derive(Debug, Parser)]
#[command(
    name = "tapelint",
    version,
    about = "Check structured output schemas, inspect live responses and estimate token budgets."
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum OutputFormat {
    Text,
    Json,
    Sarif,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum SimpleFormat {
    Text,
    Json,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum ProbeMode {
    KeyOrder,
    /// Compare three matched ledger schemas (3 requests per repetition, excluded from all).
    PrefixProof,
    Starvation,
    Load,
    All,
}

const OPENROUTER: &str = "https://openrouter.ai/api/v1";

impl ProbeMode {
    async fn run(self, cfg: &ProbeConfig) -> Result<Report, tapelint_probe::ProbeError> {
        match self {
            ProbeMode::KeyOrder => run_key_order_probe(cfg).await.map(Report::Key),
            ProbeMode::PrefixProof => run_prefix_probe(cfg).await.map(Report::Prefix),
            ProbeMode::Starvation => run_starvation_probe(cfg).await.map(Report::Starvation),
            ProbeMode::Load => run_load_probe(cfg).await.map(Report::Load),
            ProbeMode::All => run_all_probes(cfg).await.map(|r| Report::All(Box::new(r))),
        }
    }
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Preview or score eight dependent-field controls. Try --demo offline.
    Audit(audit::Args),
    /// Expand a frozen catalog or rehearse a comparison using saved weeks.
    Run(watch::Watch),
    /// Preview a fixed synthetic test or execute the exact plan you reviewed.
    Doctor {
        #[arg(long,value_parser=["local","hosted"])]
        profile: String,
        #[arg(long)]
        config: PathBuf,
        #[arg(long, required_unless_present = "approve", conflicts_with = "approve")]
        plan: bool,
        #[arg(long)]
        approve: Option<String>,
        /// Write raw local replies to a new private file.
        #[arg(long, requires = "approve")]
        save_local: Option<PathBuf>,
    },
    /// Score a saved JSONL study without making requests.
    Replay(offline::Input),
    /// Trace schema changes and group emitted order by route.
    Inspect(offline::Input),
    /// Match saved attempts and identify regressions.
    Compare(offline::Comparison),
    /// Statically lint JSON Schema, Python (Pydantic/dataclass/TypedDict/DSPy), and TypeScript/JS (Zod/Ax/interface) files.
    Check {
        /// Files or directories to scan (respects .gitignore).
        #[arg(required = true)]
        paths: Vec<PathBuf>,

        /// Output format: text, json, or sarif.
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,

        /// Treat warnings as failures (non-zero exit code).
        #[arg(long)]
        strict: bool,

        /// Reorder fields in place using inferred and configured dependencies.
        #[arg(long)]
        fix: bool,

        /// Path to tapelint.toml (auto-discovered if omitted).
        #[arg(long)]
        config: Option<PathBuf>,

        /// Optional prompt instructions to audit for prompt-vs-schema contradictions (TL008).
        #[arg(long, default_value = "")]
        instructions: String,
    },

    /// Probe a live OpenAI-compatible/OpenRouter/vLLM endpoint for silent key sorting, reasoning starvation, or load corruption.
    Probe {
        /// Base URL of OpenAI-compatible API (e.g. https://openrouter.ai/api/v1 or http://localhost:8000/v1).
        #[arg(long)]
        base_url: String,

        /// Target model identifier.
        #[arg(long)]
        model: String,

        /// API key environment variable. Defaults to OPENROUTER_API_KEY only on OpenRouter.
        #[arg(long)]
        api_key_env: Option<String>,

        /// Probe suite to run. The prefix experiment is opt-in.
        #[arg(long, value_enum, default_value_t = ProbeMode::KeyOrder)]
        mode: ProbeMode,

        /// Optional custom JSON Schema file for wire key-order probing.
        #[arg(long)]
        schema: Option<PathBuf>,

        /// Number of probe repetitions.
        #[arg(long, default_value_t = 16)]
        reps: usize,

        /// Maximum concurrent probe requests.
        #[arg(long, default_value_t = 4)]
        concurrency: usize,

        /// Completion max_tokens budget.
        #[arg(long, default_value_t = 2048)]
        max_tokens: u32,

        /// Reserved JSON tail tokens for starvation probe.
        #[arg(long, default_value_t = 256)]
        reserve: u32,

        /// Request timeout in seconds.
        #[arg(long, default_value_t = 60)]
        timeout: u64,

        /// Extra JSON object merged into request bodies (e.g. '{"provider":{"ignore":["Example"]}}').
        #[arg(long)]
        extra_body: Option<String>,

        /// Print a per-provider summary to stdout in place of the detailed report.
        #[arg(long, value_enum, conflicts_with = "format")]
        emit_scorecard: Option<CardFormat>,

        /// Output format: text or json.
        #[arg(long, value_enum, default_value_t = SimpleFormat::Text)]
        format: SimpleFormat,
    },

    /// Run 14 OpenRouter calls per pinned route and print one Markdown snapshot.
    Scorecard {
        /// JSON array of one to four model/provider objects.
        #[arg(long, env = "TAPELINT_ROUTES", hide_env_values = true)]
        routes: String,
    },

    /// Calculate suggested reserve-tail reasoning budgets and emit config snippets for vLLM, OpenRouter, LiteLLM, DSPy, or Ax.
    Budget {
        /// Total completion max_tokens cap.
        #[arg(long)]
        max_tokens: Option<u32>,

        /// Tokens reserved for the final structured JSON payload.
        #[arg(long)]
        reserve: Option<u32>,

        /// Optional schema file (.json, .py, .ts) to estimate minimum JSON tail tokens.
        #[arg(long)]
        schema: Option<PathBuf>,

        /// Target runtime/framework: vllm, openrouter, litellm, dspy, or ax.
        #[arg(long)]
        target: Option<String>,

        /// Output format: text or json.
        #[arg(long, value_enum, default_value_t = SimpleFormat::Text)]
        format: SimpleFormat,
    },

    /// Plan, run or replay a configurable structured-output experiment.
    Eval(Box<experiment::Eval>),
    /// Preview or run capability checks against a local model server.
    Detect(experiment::Provider),
    /// Serve thirteen MCP tools for saved replies, audits, lint and approved local probes.
    Mcp,

    /// Serve editor diagnostics and code actions over LSP stdio.
    Lsp,

    /// Scaffold a default tapelint.toml configuration file in the current directory.
    Init {
        /// Overwrite an existing tapelint.toml if present.
        #[arg(long)]
        force: bool,
    },
}

fn collect_target_files(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for path in paths {
        if path.is_file() {
            if SourceKind::from_path(path).is_some() {
                files.push(path.clone());
            }
        } else if path.is_dir() {
            let walker = WalkBuilder::new(path)
                .hidden(false)
                .git_ignore(true)
                .build();
            for entry in walker.flatten() {
                let p = entry.path();
                if p.is_file() && SourceKind::from_path(p).is_some() {
                    files.push(p.to_path_buf());
                }
            }
        }
    }
    files.sort();
    files.dedup();
    files
}

fn load_config(explicit: Option<&Path>, paths: &[PathBuf]) -> Result<TapelintConfig, String> {
    if let Some(cfg_path) = explicit {
        return TapelintConfig::from_file(cfg_path).map_err(|e| e.to_string());
    }
    if let Some(first) = paths.first()
        && let Some((_, cfg)) = TapelintConfig::discover(first).map_err(|e| e.to_string())?
    {
        return Ok(cfg);
    }
    if let Ok(cwd) = std::env::current_dir()
        && let Some((_, cfg)) = TapelintConfig::discover(&cwd).map_err(|e| e.to_string())?
    {
        return Ok(cfg);
    }
    Ok(TapelintConfig::default())
}

fn run_check(
    paths: &[PathBuf],
    format: OutputFormat,
    strict: bool,
    fix: bool,
    config_path: Option<&Path>,
    instructions: &str,
) -> ExitCode {
    for p in paths {
        if !p.exists() {
            eprintln!("error: path not found: {}", p.display());
            return ExitCode::from(1);
        }
    }

    let config = match load_config(config_path, paths) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(1);
        }
    };

    let files = collect_target_files(paths);
    if files.is_empty() {
        eprintln!("warning: no supported schema files (.json, .py, .ts, .tsx, .js) found");
        return ExitCode::SUCCESS;
    }

    let mut fix_failed = false;
    if fix {
        for file in &files {
            let raw = match std::fs::read_to_string(file) {
                Ok(raw) => raw,
                Err(e) => {
                    eprintln!("error: failed to read {}: {e}", file.display());
                    return ExitCode::from(1);
                }
            };
            match fix_source(file, &raw, &config) {
                Ok(res) if !res.edits.is_empty() => {
                    if let Err(e) = std::fs::write(file, res.text) {
                        eprintln!("error: failed to write fixed {}: {e}", file.display());
                        return ExitCode::from(1);
                    }
                    for edit in res.edits {
                        eprintln!("fixed {}: {edit}", file.display());
                    }
                }
                Ok(_) => {}
                Err(e) => {
                    fix_failed = true;
                    eprintln!("error: could not autofix {}: {e}", file.display());
                }
            }
        }
    }

    let results: Vec<Result<Vec<LintReport>, String>> = files
        .par_iter()
        .map(|file| {
            let docs = parse_file(file, instructions).map_err(|e| e.to_string())?;
            Ok(docs
                .iter()
                .map(|doc| lint_document_with_config(doc, &config))
                .collect())
        })
        .collect();

    let mut reports = Vec::new();
    let mut parse_errors = Vec::new();
    for res in results {
        match res {
            Ok(mut rs) => reports.append(&mut rs),
            Err(e) => parse_errors.push(e),
        }
    }

    for err in &parse_errors {
        eprintln!("parse error: {err}");
    }

    let all_passed =
        !fix_failed && parse_errors.is_empty() && reports.iter().all(|r| r.passed(strict));
    let use_color = std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none();
    let rendered = match format {
        OutputFormat::Text => format_text(&reports, use_color),
        OutputFormat::Json => format_json_with_status(&reports, all_passed),
        OutputFormat::Sarif => format_sarif(&reports),
    };
    print!("{rendered}");
    if !rendered.ends_with('\n') {
        println!();
    }

    if all_passed {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn print_key_order_text(r: &KeyOrderProbeReport) {
    let status = if r.healthy { "HEALTHY" } else { "UNHEALTHY" };
    println!(
        "key-order probe: {status} ({}/{} passed, failure_rate={:.1}%, top_reorder={:.1}%, nested_reorder={:.1}%, alpha_sort={:.1}%, placeholder={:.1}%, max_tokens_exceeded={})",
        r.passed_reps,
        r.reps,
        r.failure_rate * 100.0,
        r.top_level_reorder_rate * 100.0,
        r.nested_reorder_rate * 100.0,
        r.alphabetical_sort_rate * 100.0,
        r.placeholder_rate * 100.0,
        r.max_tokens_exceeded_count,
    );
    if !r.provider_breakdown.is_empty() {
        println!("  provider breakdown:");
        for (prov, stats) in &r.provider_breakdown {
            println!(
                "    - {prov}: total={}, reordered={}, alphabetical={}, placeholder={}",
                stats.total, stats.reordered, stats.alphabetical, stats.placeholder
            );
        }
    }
    for f in r.findings.iter().filter(|f| !f.ok).take(5) {
        println!(
            "  [rep {}] {}: {}",
            f.probe_id,
            f.failure_kinds.join(","),
            f.detail
        );
    }
}

fn print_starvation_text(r: &StarvationProbeReport) {
    let status = if r.healthy { "HEALTHY" } else { "UNHEALTHY" };
    println!(
        "starvation probe: {status} (reps={}, shared_passed={}, reserved_passed={}, shared_trunc={:.1}%, reserved_trunc={:.1}%, cap_ignored={}, max_tokens_exceeded={})",
        r.reps,
        r.shared_passed,
        r.reserved_passed,
        r.shared_length_truncation_rate * 100.0,
        r.reserved_length_truncation_rate * 100.0,
        r.cap_ignored_count,
        r.max_tokens_exceeded_count,
    );
    for f in r.findings.iter().filter(|f| !f.ok).take(5) {
        println!(
            "  [rep {} {}] {}: {}",
            f.probe_id,
            f.arm,
            f.failure_kinds.join(","),
            f.detail
        );
    }
}

fn print_load_text(r: &LoadProbeReport) {
    let status = if r.healthy { "HEALTHY" } else { "UNHEALTHY" };
    println!(
        "load probe: {status} ({}/{} passed, failure_rate={:.1}%, max_tokens_exceeded={})",
        r.passed_probes,
        r.total_probes,
        r.failure_rate * 100.0,
        r.max_tokens_exceeded_count,
    );
    for f in r.findings.iter().filter(|f| !f.ok).take(5) {
        println!(
            "  [probe {}] {}: {}",
            f.probe_id,
            f.failure_kind.as_deref().unwrap_or("error"),
            f.detail
        );
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_probe_cmd(
    base_url: String,
    model: String,
    api_key_env: Option<String>,
    mode: ProbeMode,
    schema_path: Option<PathBuf>,
    reps: usize,
    concurrency: usize,
    max_tokens: u32,
    reserve_tokens: u32,
    timeout_secs: u64,
    extra_body_str: Option<String>,
    emit_scorecard: Option<CardFormat>,
    format: SimpleFormat,
) -> ExitCode {
    let api_key = api_key_env
        .as_deref()
        .or_else(|| (base_url.trim_end_matches('/') == OPENROUTER).then_some("OPENROUTER_API_KEY"))
        .and_then(|key| std::env::var(key).ok())
        .unwrap_or_else(|| "EMPTY".to_string());

    let schema = if let Some(sp) = schema_path {
        match std::fs::read_to_string(&sp) {
            Ok(raw) => match serde_json::from_str::<Value>(&raw) {
                Ok(v) => Some(v),
                Err(e) => {
                    eprintln!("error: invalid JSON in schema {}: {e}", sp.display());
                    return ExitCode::from(1);
                }
            },
            Err(e) => {
                eprintln!("error: failed to read schema {}: {e}", sp.display());
                return ExitCode::from(1);
            }
        }
    } else {
        None
    };

    let extra_body = if let Some(raw) = extra_body_str {
        match serde_json::from_str::<Value>(&raw) {
            Ok(Value::Object(map)) => Some(map),
            Ok(_) => {
                eprintln!("error: --extra-body must be a JSON object");
                return ExitCode::from(1);
            }
            Err(e) => {
                eprintln!("error: invalid JSON in --extra-body: {e}");
                return ExitCode::from(1);
            }
        }
    } else {
        None
    };

    let cfg = ProbeConfig {
        base_url,
        model,
        api_key,
        reps,
        concurrency,
        max_tokens,
        reserve_tokens,
        timeout_secs,
        temperature: 0.0,
        schema,
        extra_body,
    };

    let report = match mode.run(&cfg).await {
        Ok(r) => r,
        Err(e) => {
            eprintln!("probe error: {e}");
            return ExitCode::from(2);
        }
    };
    let card = || report.scorecard(&cfg);
    match (emit_scorecard, format) {
        (Some(CardFormat::Json), _) => {
            println!("{}", serde_json::to_string_pretty(&card()).unwrap())
        }
        (Some(CardFormat::Markdown), _) => print!("{}", card().markdown()),
        (None, SimpleFormat::Json) => {
            println!("{}", serde_json::to_string_pretty(&report).unwrap())
        }
        (None, SimpleFormat::Text) => match &report {
            Report::Key(r) => print_key_order_text(r),
            Report::Load(r) => print_load_text(r),
            Report::Starvation(r) => print_starvation_text(r),
            Report::Prefix(_) => print!("{}", card().markdown()),
            Report::All(r) => {
                if let Some(ko) = &r.key_order {
                    print_key_order_text(ko);
                }
                if let Some(st) = &r.starvation {
                    print_starvation_text(st);
                }
                if let Some(ld) = &r.load {
                    print_load_text(ld);
                }
            }
        },
    }
    if report.healthy() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(2)
    }
}

fn run_budget_cmd(
    max_tokens: u32,
    reserve: u32,
    schema_path: Option<PathBuf>,
    target_str: &str,
    format: SimpleFormat,
) -> ExitCode {
    let target = match BudgetTarget::parse(target_str) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(1);
        }
    };

    let schema_doc = if let Some(sp) = schema_path {
        match parse_file(&sp, "") {
            Ok(docs) => docs.into_iter().next(),
            Err(e) => {
                eprintln!("error: failed to parse schema {}: {e}", sp.display());
                return ExitCode::from(1);
            }
        }
    } else {
        None
    };

    let advice = match compute_reserve_budget(max_tokens, reserve, target, schema_doc.as_ref()) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(1);
        }
    };

    match format {
        SimpleFormat::Json => {
            println!(
                "{}",
                serde_json::to_string_pretty(&advice).unwrap_or_default()
            );
        }
        SimpleFormat::Text => {
            println!("target:               {}", advice.target.as_str());
            println!("max_tokens:           {}", advice.max_tokens);
            println!("reserve_tokens:       {}", advice.reserve_tokens);
            println!("reasoning_max_tokens: {}", advice.reasoning_max_tokens);
            if let Some(est) = advice.estimated_schema_min_tokens {
                println!("estimated_json_floor: ~{est} tokens");
            }
            for w in &advice.warnings {
                println!("warning: {w}");
            }
            println!("\nConfig snippet:\n{}\n", advice.config_snippet);
            println!("{}", advice.upstream_note);
        }
    }

    ExitCode::SUCCESS
}

fn run_init_cmd(force: bool) -> ExitCode {
    let target = PathBuf::from("tapelint.toml");
    if target.exists() && !force {
        eprintln!("error: tapelint.toml already exists (pass --force to overwrite)");
        return ExitCode::from(1);
    }
    match std::fs::write(&target, TapelintConfig::example_toml()) {
        Ok(()) => {
            println!("Created tapelint.toml");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: failed to write tapelint.toml: {e}");
            ExitCode::from(1)
        }
    }
}

#[tokio::main(flavor = "current_thread")]
pub async fn run() -> ExitCode {
    dispatch(Cli::parse()).await
}

#[tokio::main(flavor = "current_thread")]
pub async fn run_args(args: Vec<String>) -> ExitCode {
    dispatch(Cli::parse_from(args)).await
}

async fn dispatch(cli: Cli) -> ExitCode {
    match cli.command {
        Commands::Audit(args) => audit::run(args).await,
        Commands::Run(args) => watch::run(args),
        Commands::Doctor {
            profile,
            config,
            approve,
            save_local,
            ..
        } => {
            use tapelint_probe::doctor::{Plan, now};
            let result = async {
                let text = std::fs::read_to_string(config).map_err(|_| "cannot read profile")?;
                let plan = Plan::read(&profile, &text)?;
                match approve {
                    Some(token) => {
                        if !plan.approved(&token, now()) {
                            return Err("invalid or expired approval");
                        }
                        let mut file = if let Some(path) = save_local {
                            if profile != "local" {
                                return Err("only local replies can be saved");
                            }
                            let mut options = std::fs::OpenOptions::new();
                            #[cfg(unix)]
                            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
                            Some(
                                options
                                    .write(true)
                                    .create_new(true)
                                    .open(path)
                                    .map_err(|_| "select a new writable file")?,
                            )
                        } else {
                            None
                        };
                        plan.execute(&token, file.as_mut().map(|f| f as &mut dyn std::io::Write))
                            .await
                    }
                    None => Ok(plan.preview(now())),
                }
            }
            .await;
            match result {
                Ok(v) => {
                    println!("{v}");
                    ExitCode::from(u8::from(!v["stopped"].is_null()))
                }
                Err(e) => {
                    eprintln!("{e}");
                    ExitCode::from(2)
                }
            }
        }
        Commands::Replay(args) => offline::run(args, false),
        Commands::Inspect(args) => offline::run(args, true),
        Commands::Compare(args) => offline::compare(args),
        Commands::Check {
            paths,
            format,
            strict,
            fix,
            config,
            instructions,
        } => run_check(
            &paths,
            format,
            strict,
            fix,
            config.as_deref(),
            &instructions,
        ),
        Commands::Probe {
            base_url,
            model,
            api_key_env,
            mode,
            schema,
            reps,
            concurrency,
            max_tokens,
            reserve,
            timeout,
            extra_body,
            emit_scorecard,
            format,
        } => {
            run_probe_cmd(
                base_url,
                model,
                api_key_env,
                mode,
                schema,
                reps,
                concurrency,
                max_tokens,
                reserve,
                timeout,
                extra_body,
                emit_scorecard,
                format,
            )
            .await
        }
        Commands::Budget {
            max_tokens,
            reserve,
            schema,
            target,
            format,
        } => {
            let defaults = match load_config(None, schema.as_slice()) {
                Ok(cfg) => cfg.budget,
                Err(e) => {
                    eprintln!("error: {e}");
                    return ExitCode::FAILURE;
                }
            };
            run_budget_cmd(
                max_tokens.unwrap_or(defaults.default_max_tokens),
                reserve.unwrap_or(defaults.default_reserve_tokens),
                schema,
                target.as_deref().unwrap_or(&defaults.default_target),
                format,
            )
        }
        Commands::Scorecard { routes } => {
            let cfg = ProbeConfig {
                api_key: std::env::var("OPENROUTER_API_KEY").unwrap_or_default(),
                reps: 2,
                concurrency: 2,
                timeout_secs: 30,
                ..Default::default()
            };
            match scorecard::refresh(&routes, cfg).await {
                Ok(snapshot) => {
                    print!("{snapshot}");
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("scorecard: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        Commands::Lsp => match lsp::run() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("LSP error: {e}");
                ExitCode::FAILURE
            }
        },
        Commands::Eval(args) => experiment::evaluate(*args).await,
        Commands::Detect(args) => experiment::detect(args).await,
        Commands::Mcp => match mcp::run_mcp_stdio().await {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("mcp server error: {e}");
                ExitCode::from(1)
            }
        },
        Commands::Init { force } => run_init_cmd(force),
    }
}
