use crate::offline::{self, Format};
use clap::Args;
use serde_json::{Value, json};
use std::{
    fs::{File, OpenOptions},
    io::{BufReader, Read, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};
use tapelint_eval::{
    experiment::{Experiment, suite},
    parse,
};
use tapelint_probe::{
    doctor::now,
    inference::{self, Batch, Detection, Run},
};

#[derive(Debug, Args)]
pub struct Provider {
    /// Provider profile JSON file. Omitting approval always previews.
    #[arg(long)]
    provider: PathBuf,
    /// Token printed by the matching preview.
    #[arg(long)]
    approve: Option<String>,
}

#[derive(Debug, Args)]
pub struct Eval {
    /// JSONL examples, replacing any dataset in the selected configuration.
    dataset: Option<PathBuf>,
    #[arg(long, conflicts_with = "suite")]
    config: Option<PathBuf>,
    /// Built-in invoices, inventory, support, stock or ledger.
    #[arg(long)]
    suite: Option<String>,
    #[arg(long)]
    schema: Option<PathBuf>,
    /// Template with literal {input}.
    #[arg(long)]
    prompt: Option<String>,
    #[arg(long, value_delimiter = ',')]
    variants: Option<Vec<String>>,
    #[arg(long, value_delimiter = ',')]
    answer_fields: Option<Vec<String>>,
    #[arg(long, value_delimiter = ',')]
    checks: Option<Vec<String>>,
    #[arg(long)]
    repeats: Option<usize>,
    /// Compare another run of this design against the candidate in --records.
    #[arg(long, requires = "records")]
    baseline: Option<PathBuf>,
    /// Replay saved receipts offline.
    #[arg(long, conflicts_with = "provider")]
    records: Option<PathBuf>,
    /// Provider JSON file. Preview before dispatch.
    #[arg(long)]
    provider: Option<PathBuf>,
    /// JSON object mapping profile names to provider settings. First is baseline.
    #[arg(long, conflicts_with = "provider")]
    profiles: Option<PathBuf>,
    /// Select one profile for offline scoring or private receipt export.
    #[arg(long,requires_all=["profiles","records"])]
    profile: Option<String>,
    #[arg(long, requires = "profile")]
    export_receipts: Option<PathBuf>,
    /// Maximum simultaneous requests across profiles.
    #[arg(long, requires = "profiles")]
    concurrency: Option<usize>,
    #[arg(long, requires = "profiles")]
    stop_micros: Option<u64>,
    /// Resume a batch journal. Preview again before approving a new file.
    #[arg(long, requires = "profiles", conflicts_with = "records")]
    resume: Option<PathBuf>,
    /// Check gold outputs and explicit negative controls offline.
    #[arg(long,conflicts_with_all=["provider","profiles","records","approve"])]
    validate_grader: bool,
    /// Export the selected variant as a standalone Study JSONL.
    #[arg(long,requires_all=["records","variant"],conflicts_with_all=["profiles","baseline"])]
    export_study: Option<PathBuf>,
    #[arg(long, requires = "export_study")]
    variant: Option<String>,
    #[arg(long, conflicts_with = "records")]
    approve: Option<String>,
    /// Create a private JSONL file for local replay.
    #[arg(long, requires = "approve")]
    save: Option<PathBuf>,
    /// Require all predictions to pass, or no losses or gaps with --baseline.
    #[arg(long)]
    strict: bool,
    #[arg(long, value_enum, default_value = "text")]
    format: Format,
}

fn read(path: &Path, lines: bool) -> Result<Value, String> {
    let file = File::open(path).map_err(|_| "cannot open experiment input")?;
    let mut text = String::new();
    let limit = if lines { 64 } else { 4 } * 1024 * 1024;
    BufReader::new(file)
        .take(limit + 1)
        .read_to_string(&mut text)
        .map_err(|_| "cannot read UTF-8 experiment input")?;
    if text.len() as u64 > limit {
        return Err("experiment input too large".into());
    }
    if !lines {
        return Ok(parse(&text)?);
    }
    text.lines()
        .enumerate()
        .filter(|(_, s)| !s.trim().is_empty())
        .map(|(i, s)| parse(s).map_err(|err| format!("line {}: {err}", i + 1)))
        .collect()
}

fn create(path: &Path) -> Result<File, String> {
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|_| "cannot create receipts file, choose a new path".into())
}

fn write_rows(path: &Path, rows: &Value) -> Result<(), String> {
    let mut file = create(path)?;
    for row in rows.as_array().ok_or("expected records")? {
        writeln!(file, "{row}").map_err(|_| "cannot write records")?;
    }
    Ok(())
}

impl Eval {
    async fn run(&self) -> Result<Value, String> {
        let mut config = match (&self.suite, &self.config) {
            (Some(s), _) => suite(s)?,
            (_, Some(p)) => read(p, false)?,
            _ => json!({}),
        };
        if !config.is_object() {
            return Err("experiment configuration must be an object".into());
        }
        if let Some(path) = &self.dataset {
            if self.suite.is_some() {
                config.as_object_mut().unwrap().remove("controls");
            }
            config["dataset"] = read(path, true)?
        }
        if let Some(path) = &self.schema {
            config["schema"] = read(path, false)?
        }
        for (field, v) in [
            ("prompt", json!(self.prompt)),
            ("variants", json!(self.variants)),
            ("checks", json!(self.checks)),
            ("answer_fields", json!(self.answer_fields)),
            ("repeats", json!(self.repeats)),
        ] {
            if !v.is_null() {
                config[field] = v
            }
        }
        let experiment = Experiment::new(&config)?;
        if self.validate_grader {
            return experiment.validate_grader();
        }
        if let Some(p) = &self.profiles {
            if self.baseline.is_some() && self.profile.is_none() {
                return Err("batch comparisons use the first named profile as baseline".into());
            }
            let events = self
                .resume
                .as_ref()
                .or(self.records.as_ref())
                .map(|p| read(p, true))
                .transpose()?
                .unwrap_or_else(|| json!([]));
            let batch = Batch::new(
                &experiment,
                &read(p, false)?,
                self.concurrency.unwrap_or(1),
                &events,
            )?
            .with_stop_micros(self.stop_micros)?;
            if let Some(name) = &self.profile {
                let records = batch.profile_receipts(name)?;
                if let Some(path) = &self.export_receipts {
                    write_rows(path, &records)?;
                }
                return score(&experiment, &records, self.baseline.as_deref());
            }
            let result = if self.records.is_some() {
                batch.snapshot()
            } else if let Some(token) = &self.approve {
                inference::execute_saved(
                    &batch,
                    token,
                    self.save
                        .as_deref()
                        .ok_or("batch execution requires --save NEW.jsonl")?,
                )
                .await?
            } else {
                return Ok(batch.preview(now()));
            };
            return inference::report(&experiment, &result);
        }
        if self.approve.is_some() && self.provider.is_none() {
            return Err("approval requires --provider or --profiles".into());
        }
        if let Some(path) = &self.records {
            let records = experiment.receipts(&read(path, true)?)?;
            if let Some(out) = &self.export_study {
                let rows = experiment.study_records(&records, self.variant.as_deref())?;
                write_rows(out, &rows)?;
            }
            return score(&experiment, &records, self.baseline.as_deref());
        }
        let Some(provider) = &self.provider else {
            return Ok(experiment.plan());
        };
        let run = Run::new(&experiment, &read(provider, false)?)?;
        let Some(approval) = &self.approve else {
            return Ok(run.preview(now()));
        };
        let mut result = run
            .execute_with_receipts(approval, || {
                let mut file = self.save.as_deref().map(create).transpose()?;
                Ok(move |line: &str| {
                    if let Some(file) = &mut file {
                        file.write_all(line.as_bytes())
                            .map_err(|_| "cannot save receipt, stopped dispatch")?;
                    }
                    Ok(())
                })
            })
            .await?;
        let receipts = result["receipts"].take();
        let mut report = experiment.score(&receipts)?;
        result.as_object_mut().unwrap().remove("receipts");
        report["execution"] = result;
        Ok(report)
    }
}

fn score(exp: &Experiment, rows: &Value, baseline: Option<&Path>) -> Result<Value, String> {
    match baseline {
        Some(p) => exp.compare_runs(&exp.receipts(&read(p, true)?)?, rows),
        None => exp.score(rows),
    }
}

#[derive(Debug, Args)]
pub struct Design {
    #[arg(long, conflicts_with = "suite")]
    config: Option<PathBuf>,
    #[arg(long)]
    suite: Option<String>,
    /// Rebuild a batch journal offline with the original profiles.
    #[arg(long)]
    profiles: Option<PathBuf>,
}
impl Design {
    pub fn selected(&self) -> bool {
        self.config.is_some() || self.suite.is_some() || self.profiles.is_some()
    }
    pub fn replay(&self, path: &Path, base: Option<&Path>) -> Result<Value, String> {
        let config = match (&self.config, &self.suite) {
            (Some(p), _) => read(p, false)?,
            (_, Some(name)) => suite(name)?,
            _ => return Err("choose --config or --suite".into()),
        };
        let exp = Experiment::new(&config)?;
        let rows = read(path, true)?;
        if let Some(p) = &self.profiles {
            if base.is_some() {
                return Err("use replay with --profiles to compare profiles within a batch".into());
            }
            return inference::report(
                &exp,
                &Batch::new(&exp, &read(p, false)?, 1, &rows)?.snapshot(),
            );
        }
        score(&exp, &exp.receipts(&rows)?, base)
    }
}

pub fn outcome(v: Value, strict: bool) -> (Value, bool) {
    let fail = !v["execution"]["stopped"].is_null()
        || !v["stopped"].is_null()
        || (strict && v["passed"] != true);
    (v, fail)
}

pub async fn evaluate(args: Eval) -> ExitCode {
    offline::output(
        args.run()
            .await
            .map(|v| outcome(v, args.strict || args.validate_grader)),
        args.format,
        false,
    )
}
pub async fn detect(args: Provider) -> ExitCode {
    let result = async {
        let detection = Detection::new(&read(&args.provider, false)?)?;
        match args.approve {
            Some(token) => detection.execute(&token).await,
            None => Ok(detection.preview(now())),
        }
    }
    .await;
    offline::output(result.map(|v| outcome(v, false)), Format::Json, false)
}
