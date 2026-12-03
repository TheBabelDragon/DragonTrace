//! DragonTrace command-line interface.

use anyhow::Result;
use chrono::Utc;
use clap::{Parser, Subcommand};
use dragontrace_types::{AggregateMetrics, ProximityBand};
use node_identity::NodeKeypair;
use std::path::PathBuf;
use trace_journal::TraceJournal;

#[derive(Parser)]
#[command(name = "dragontrace", version = "0.1.0", about = "DragonTrace CLI")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    GenIdentity {
        #[arg(long)]
        label: Option<String>,
    },
    Verify {
        #[arg(value_name = "JOURNAL")]
        path: PathBuf,
    },
    Replay {
        #[arg(value_name = "JOURNAL")]
        path: PathBuf,
        #[arg(long)]
        json: bool,
    },
    Export {
        #[arg(value_name = "JOURNAL")]
        path: PathBuf,
        #[arg(value_name = "OUT")]
        out: PathBuf,
    },
    Metrics {
        #[arg(value_name = "JOURNAL", num_args = 1..)]
        paths: Vec<PathBuf>,
    },
    Expire {
        #[arg(value_name = "JOURNAL")]
        path: PathBuf,
    },
    Info,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Commands::GenIdentity { label } => {
            let kp = NodeKeypair::generate();
            let id = kp.node_id();
            println!("node_id:  {}", id.to_hex());
            println!("short:    {}", id.short());
            if let Some(l) = label {
                println!("label:    {}", l);
            }
            println!("# Private key material is not printed. Store securely offline.");
        }
        Commands::Verify { path } => {
            let j = TraceJournal::open(&path)?;
            j.verify_integrity()?;
            println!("OK  {} records, next_seq={}", j.len(), j.next_sequence());
        }
        Commands::Replay { path, json } => {
            let j = TraceJournal::open(&path)?;
            j.verify_integrity()?;
            for ev in j.replay() {
                if json {
                    println!("{}", serde_json::to_string(ev)?);
                } else {
                    println!(
                        "seq={:<4} band={:<10} token={}… dur={:?}ms node={}",
                        ev.sequence,
                        ev.proximity_band,
                        &ev.encounter_token.to_hex()[..8],
                        ev.encounter_duration_ms,
                        ev.node_id.short()
                    );
                }
            }
        }
        Commands::Export { path, out } => {
            let j = TraceJournal::open(&path)?;
            j.export_jsonl(&out)?;
            println!("exported {} records → {}", j.len(), out.display());
        }
        Commands::Metrics { paths } => {
            let mut m = AggregateMetrics::default();
            let mut total_dur = 0u64;
            let mut dur_count = 0u64;
            let mut integrity_ok = true;
            for p in &paths {
                let j = TraceJournal::open(p)?;
                // Any failed verification makes the aggregate report fail.
                integrity_ok &= j.verify_integrity().is_ok();
                for ev in j.replay() {
                    m.total_encounters += 1;
                    match ev.proximity_band {
                        ProximityBand::Immediate => m.immediate_count += 1,
                        ProximityBand::Near => m.near_count += 1,
                        ProximityBand::Far => m.far_count += 1,
                        ProximityBand::Distant => m.distant_count += 1,
                        ProximityBand::Unknown => m.unknown_count += 1,
                    }
                    if let Some(d) = ev.encounter_duration_ms {
                        total_dur += d;
                        dur_count += 1;
                    }
                }
            }
            m.journal_integrity_ok = integrity_ok;
            if dur_count > 0 {
                m.avg_duration_ms = total_dur as f64 / dur_count as f64;
            }
            println!("{}", serde_json::to_string_pretty(&m)?);
        }
        Commands::Expire { path } => {
            let mut j = TraceJournal::open(&path)?;
            let purged = j.expire(Utc::now())?;
            println!("purged {} expired records; remaining {}", purged, j.len());
        }
        Commands::Info => {
            println!("DragonTrace CLI v0.1.0");
            println!("schema_version: {}", dragontrace_types::SCHEMA_VERSION);
            println!(
                "privacy: no permanent third-party identifiers, rotating tokens, local-first"
            );
        }
    }
    Ok(())
}
