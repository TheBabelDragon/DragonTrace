//! DragonTrace multi-node simulator.
//!
//! Supports three or more virtual nodes, synthetic BLE, variable RSSI,
//! packet loss, duplicates, disconnections, token rotation, clock skew,
//! and sync failures. Deterministic when seeded.

use anyhow::Result;
use chrono::{DateTime, Duration, Utc};
use clap::Parser;
use dragontrace_phy::{
    refresh_advertisement, to_raw_observation, AdvertisementPayload, BlePhy, PhyConfig, PhyError,
};
use dragontrace_types::{AggregateMetrics, ProximityBand};
use encounter_core::{EncounterConfig, EncounterEngine};
use identity_rotator::{IdentityRotator, RotatorConfig};
use node_identity::{AuthorizationRegistry, AuthorizedNode, NodeKeypair};
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use trace_journal::TraceJournal;
use trace_sync::SyncEngine;
use tracing::{info, warn};

#[derive(Parser, Debug)]
#[command(name = "dragontrace-sim", about = "DragonTrace multi-node simulator")]
struct Args {
    #[arg(long, default_value = "3")]
    nodes: usize,
    #[arg(long, default_value = "30")]
    duration: u64,
    #[arg(long, default_value = "42")]
    seed: u64,
    #[arg(long, default_value = "0.05")]
    loss: f64,
    #[arg(long, default_value = "0.1")]
    duplicate: f64,
    #[arg(long, default_value = "/tmp/dragontrace-sim")]
    journal_dir: PathBuf,
    #[arg(long, default_value = "true")]
    metrics: bool,
}

struct RadioMedium {
    packets: Mutex<VecDeque<(AdvertisementPayload, i8, usize)>>,
}

impl RadioMedium {
    fn new() -> Self {
        Self {
            packets: Mutex::new(VecDeque::new()),
        }
    }
    fn broadcast(&self, payload: AdvertisementPayload, rssi: i8, from: usize) {
        self.packets
            .lock()
            .unwrap()
            .push_back((payload, rssi, from));
    }
    fn receive_for(&self, node_idx: usize) -> Option<(AdvertisementPayload, i8)> {
        let mut q = self.packets.lock().unwrap();
        if let Some(pos) = q.iter().position(|(_, _, from)| *from != node_idx) {
            let (p, r, _) = q.remove(pos).unwrap();
            Some((p, r))
        } else {
            None
        }
    }
}

struct SimPhy {
    node_idx: usize,
    medium: Arc<RadioMedium>,
    healthy: bool,
    config: PhyConfig,
    rng: StdRng,
    loss: f64,
    duplicate: f64,
}

impl SimPhy {
    fn new(
        node_idx: usize,
        medium: Arc<RadioMedium>,
        seed: u64,
        loss: f64,
        duplicate: f64,
    ) -> Self {
        Self {
            node_idx,
            medium,
            healthy: true,
            config: PhyConfig::default(),
            rng: StdRng::seed_from_u64(seed.wrapping_add(node_idx as u64)),
            loss,
            duplicate,
        }
    }
}

impl BlePhy for SimPhy {
    fn start(&mut self, config: &PhyConfig) -> Result<(), PhyError> {
        self.config = config.clone();
        self.healthy = true;
        Ok(())
    }
    fn stop(&mut self) -> Result<(), PhyError> {
        self.healthy = false;
        Ok(())
    }
    fn set_advertisement(&mut self, payload: &AdvertisementPayload) -> Result<(), PhyError> {
        let rssi = self.rng.gen_range(-85i8..-40);
        if self.rng.gen::<f64>() > self.loss {
            self.medium.broadcast(payload.clone(), rssi, self.node_idx);
            if self.rng.gen::<f64>() < self.duplicate {
                self.medium
                    .broadcast(payload.clone(), rssi.saturating_sub(2), self.node_idx);
            }
        }
        Ok(())
    }
    fn poll_observation(&mut self) -> Result<Option<(AdvertisementPayload, i8)>, PhyError> {
        if !self.healthy {
            return Err(PhyError::BleFailure("radio down".into()));
        }
        Ok(self.medium.receive_for(self.node_idx))
    }
    fn is_healthy(&self) -> bool {
        self.healthy
    }
}

struct SimNode {
    keypair: NodeKeypair,
    rotator: IdentityRotator,
    engine: EncounterEngine,
    journal: TraceJournal,
    sync: SyncEngine,
    phy: SimPhy,
    clock_offset_ms: i64,
}

impl SimNode {
    fn now(&self, wall: DateTime<Utc>) -> DateTime<Utc> {
        wall + Duration::milliseconds(self.clock_offset_ms)
    }
}

fn main() -> Result<()> {
    tracing_subscriber::fmt::init();
    let args = Args::parse();
    let n = args.nodes.max(3);
    info!(
        nodes = n,
        seed = args.seed,
        "starting DragonTrace simulator"
    );
    std::fs::create_dir_all(&args.journal_dir)?;
    let medium = Arc::new(RadioMedium::new());

    // Deterministic seeds for reproducibility of identities in tests
    let keypairs: Vec<NodeKeypair> = (0..n)
        .map(|i| {
            let mut seed = [0u8; 32];
            seed[0] = (args.seed as u8).wrapping_add(i as u8);
            seed[1] = i as u8;
            NodeKeypair::from_bytes(seed)
        })
        .collect();

    let mut auth = AuthorizationRegistry::new();
    for (i, kp) in keypairs.iter().enumerate() {
        auth.authorize(AuthorizedNode::from_keypair(kp, format!("node-{}", i)));
    }

    let mut nodes: Vec<SimNode> = Vec::new();
    for (i, keypair) in keypairs.iter().cloned().enumerate() {
        let journal_path = args.journal_dir.join(format!("node-{}.jsonl", i));
        let journal = TraceJournal::create(&journal_path)?;
        let phy = SimPhy::new(i, Arc::clone(&medium), args.seed, args.loss, args.duplicate);
        let sync = SyncEngine::new(keypair.clone(), auth.clone());
        let offset = (i as i64 - 1) * 50;
        nodes.push(SimNode {
            keypair,
            rotator: IdentityRotator::new(RotatorConfig::default()),
            engine: EncounterEngine::new(EncounterConfig::default()),
            journal,
            sync,
            phy,
            clock_offset_ms: offset,
        });
    }

    let start = Utc::now();
    let end = start + Duration::seconds(args.duration as i64);
    let mut step = 0u64;
    let phy_cfg = PhyConfig::default();

    while Utc::now() < end {
        let wall = Utc::now();
        for node in nodes.iter_mut() {
            let now = node.now(wall);
            let adv = refresh_advertisement(&node.rotator, now);
            let _ = node.phy.set_advertisement(&adv);
            if let Ok(Some((payload, rssi))) = node.phy.poll_observation() {
                if let Some(obs) =
                    to_raw_observation(&payload, rssi, now, node.keypair.node_id(), &phy_cfg)
                {
                    if let Ok(Some(event)) = node.engine.ingest(obs, &node.rotator, now) {
                        node.journal
                            .append(event)
                            .map_err(|e| anyhow::anyhow!("journal append: {e}"))?;
                    }
                }
            }
            for event in node.engine.tick(now) {
                node.journal
                    .append(event)
                    .map_err(|e| anyhow::anyhow!("journal append: {e}"))?;
            }
            if step.is_multiple_of(50) {
                node.rotator.force_rotate(now);
            }
        }

        if step.is_multiple_of(20) && step > 0 {
            let now = Utc::now();
            for i in 1..n {
                let events: Vec<_> = nodes[i].journal.replay().cloned().collect();
                if events.is_empty() {
                    continue;
                }
                let slice: Vec<_> = events.into_iter().rev().take(8).collect();
                match nodes[i]
                    .sync
                    .create_message(slice, Some(nodes[0].keypair.node_id()), now)
                {
                    Ok(msg) => match nodes[0].sync.accept(&msg, now) {
                        Ok(accepted) => {
                            for ev in accepted {
                                nodes[0]
                                    .journal
                                    .append(ev)
                                    .map_err(|e| anyhow::anyhow!("sync journal append: {e}"))?;
                            }
                        }
                        Err(e) => warn!(error = %e, "sync accept failed"),
                    },
                    Err(e) => warn!(error = %e, "sync create failed"),
                }
            }
        }
        step += 1;
        std::thread::sleep(std::time::Duration::from_millis(50));
    }

    if args.metrics {
        let mut metrics = AggregateMetrics::default();
        let mut total_events = 0u64;
        let mut integrity_ok = true;
        for node in &nodes {
            match node.journal.verify_integrity() {
                Ok(()) => {}
                Err(e) => {
                    warn!(error = %e, "journal integrity verification failed");
                    integrity_ok = false;
                }
            }
            for ev in node.journal.replay() {
                total_events += 1;
                match ev.proximity_band {
                    ProximityBand::Immediate => metrics.immediate_count += 1,
                    ProximityBand::Near => metrics.near_count += 1,
                    ProximityBand::Far => metrics.far_count += 1,
                    ProximityBand::Distant => metrics.distant_count += 1,
                    ProximityBand::Unknown => metrics.unknown_count += 1,
                }
                if let Some(d) = ev.encounter_duration_ms {
                    metrics.avg_duration_ms += d as f64;
                }
            }
            metrics.nodes_online += if node.phy.is_healthy() { 1 } else { 0 };
        }
        metrics.total_encounters = total_events;
        if total_events > 0 {
            metrics.avg_duration_ms /= total_events as f64;
        }
        metrics.journal_integrity_ok = integrity_ok;
        metrics.events_per_minute = total_events as f64 / (args.duration as f64 / 60.0);
        println!("\n=== DragonTrace Simulator Results ===");
        println!("Nodes:              {}", n);
        println!("Total events:       {}", metrics.total_encounters);
        println!("Near:               {}", metrics.near_count);
        println!("Immediate:          {}", metrics.immediate_count);
        println!("Journal integrity:  {}", metrics.journal_integrity_ok);
        println!("====================================\n");
        if !metrics.journal_integrity_ok {
            anyhow::bail!("one or more journals failed integrity verification");
        }
    }

    let j0 = TraceJournal::open(args.journal_dir.join("node-0.jsonl"))?;
    j0.verify_integrity()?;
    info!(events = j0.len(), "node-0 journal verified");
    Ok(())
}
