use crate::SimpleFormat;
use serde_json::Value;
use std::{path::PathBuf, process::ExitCode};
use tapelint_eval::audit::{Audit, demo};
use tapelint_probe::{audit::Run, doctor::now};

#[derive(Debug, clap::Args)]
pub struct Args {
    /// Run a synthetic example without a network or credentials.
    #[arg(long,conflicts_with_all=["model","provider","provider_name","base_url","records","approve","reverse","effort","reserve_micros","stop_micros","price_expires"])]
    demo: bool,
    #[arg(long, required_unless_present = "demo")]
    model: Option<String>,
    /// Endpoint tag or local.
    #[arg(long, required_unless_present = "demo")]
    provider: Option<String>,
    /// Expected provider display name on the receipt. Defaults to the tag.
    #[arg(long)]
    provider_name: Option<String>,
    #[arg(long)]
    effort: Option<String>,
    /// Numeric loopback API base, including /v1.
    #[arg(long)]
    base_url: Option<String>,
    /// Replay saved JSONL without dispatch.
    #[arg(long,conflicts_with_all=["approve","base_url","reverse","reserve_micros","stop_micros","price_expires"])]
    records: Option<PathBuf>,
    /// Reverse dispatch order for a matched second run.
    #[arg(long)]
    reverse: bool,
    /// Reserve per request in millionths of a US dollar.
    #[arg(long)]
    reserve_micros: Option<u64>,
    /// Dispatch threshold. A provider may charge more.
    #[arg(long)]
    stop_micros: Option<u64>,
    /// Unix seconds after which the price is stale.
    #[arg(long)]
    price_expires: Option<u64>,
    /// Approve a reviewed preview for up to ten minutes.
    #[arg(long)]
    approve: Option<String>,
    /// Save raw model replies privately to a new JSONL file.
    #[arg(long, requires = "approve")]
    save: Option<PathBuf>,
    #[arg(long,value_enum,default_value_t=SimpleFormat::Text)]
    format: SimpleFormat,
}
impl Args {
    async fn result(&self) -> Result<Value, String> {
        if self.demo {
            return Ok(demo());
        }
        let tag = self.provider.as_deref().ok_or("missing provider")?;
        let audit = Audit::new(
            self.model.as_deref().ok_or("missing model")?,
            tag,
            self.provider_name.as_deref().unwrap_or(tag),
            self.effort.as_deref().unwrap_or("default"),
        )?;
        if let Some(file) = &self.records {
            use std::io::Read;
            let mut input = String::new();
            std::fs::File::open(file)
                .and_then(|f| f.take(128 * 1024 * 1024 + 1).read_to_string(&mut input))
                .map_err(|_| "cannot read records")?;
            if input.len() > 128 * 1024 * 1024 {
                return Err("records exceed 128 MiB".into());
            }
            return audit.score(&input);
        }
        let run = Run::new(
            audit,
            self.base_url.as_deref(),
            self.reverse,
            self.reserve_micros,
            self.stop_micros,
            self.price_expires,
        )?;
        let Some(token) = &self.approve else {
            return Ok(run.preview(now()));
        };
        run.execute(token, self.save.as_deref()).await
    }
}
pub async fn run(args: Args) -> ExitCode {
    match args.result().await {
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
        Ok(v) => {
            if matches!(args.format, SimpleFormat::Json) || v.get("tasks").is_some() {
                println!("{v}")
            } else {
                if v["synthetic"] == true {
                    println!(
                        "Synthetic example • offline\nExpected 36 − 51 = −15, copied −15.\nReceived 25 − 10 = 15, copied 15. Both counters are wrong."
                    );
                }
                println!(
                    "{} planned · {} sent · {} verified · {} valid · {} correct answers · {} fully correct",
                    v["planned"], v["sent"], v["verified"], v["valid"], v["correct"], v["full"]
                );
                println!(
                    "Order {} · {} exact · {} wrong but consistent and copied",
                    v["signature"].as_str().unwrap(),
                    v["exact"],
                    v["copied_wrong"]
                );
                for item in v["items"].as_array().unwrap() {
                    let id = item["id"].as_str().unwrap();
                    if item["sent"] != true {
                        println!("{id} · no receipt")
                    } else if item["verified"] != true {
                        println!("{id} · unverified route or HTTP status")
                    } else if item["valid"] != true {
                        println!("{id} · unusable reply · {}", item["diagnosis"]["symptom"])
                    } else if item["full"] != true {
                        println!("{id} · check {}", item["diff"])
                    } else if item["exact"] != true {
                        println!("{id} · values correct · observed {}", item["observed"])
                    }
                }
                if v["synthetic"] == true {
                    println!(
                        "Separate order check · {} came back as {}. All values are correct.",
                        v["order_only"]["requested"], v["order_only"]["observed"]
                    );
                    return ExitCode::SUCCESS;
                }
                println!(
                    "{} likely exhaustion · {} possible · {} µUSD known · {} unpriced",
                    v["exhausted"], v["possible_exhaustion"], v["cost_micros"], v["unpriced"]
                );
                if !v["stopped"].is_null() {
                    println!("Stopped {}", v["stopped"])
                }
            }
            ExitCode::SUCCESS
        }
    }
}
