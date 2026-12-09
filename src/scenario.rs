use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    path::Path,
};

use anyhow::{Context, Result, ensure};
use axum::body::Bytes;
use serde::{Deserialize, Serialize};

use crate::bedrock::{self, HeaderId};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    schema_version: u32,
    bedrock_commit: String,
    chain_id: String,
    anchor_height: u64,
    blocks: BTreeMap<String, BlockSpec>,
    stages: Vec<StageSpec>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BlockSpec {
    parent: Option<String>,
    body: String,
    record_op: Option<[usize; 2]>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StageSpec {
    id: String,
    tip: String,
    lib: String,
    stored: Vec<String>,
    #[serde(default)]
    expect: BTreeMap<String, Observation>,
    #[serde(default)]
    faults: BTreeMap<String, Fault>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Observation {
    Absent,
    Provisional,
    Finalized,
}

#[derive(Clone, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum Fault {
    Delay {
        delay_ms: u64,
    },
    Error {
        status: u16,
        body: Option<ErrorBody>,
    },
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ErrorBody {
    pub code: u16,
    pub message: String,
}

#[derive(Deserialize)]
struct BlockBody {
    header: Header,
    #[serde(rename = "uncle_headers")]
    _uncle_headers: Vec<serde_json::Value>,
    transactions: Vec<Transaction>,
}

#[derive(Deserialize)]
struct Header {
    id: HeaderId,
    parent_block: HeaderId,
    slot: u64,
    #[serde(rename = "body_root")]
    _body_root: HeaderId,
    #[serde(rename = "proof_of_leadership")]
    _proof_of_leadership: LeadershipProof,
}

#[derive(Deserialize)]
struct LeadershipProof {
    #[serde(rename = "proof")]
    _proof: String,
    #[serde(rename = "entropy_contribution")]
    _entropy_contribution: HeaderId,
    #[serde(rename = "leader_key")]
    _leader_key: HeaderId,
    #[serde(rename = "voucher_cm")]
    _voucher_cm: HeaderId,
}

#[derive(Deserialize)]
struct Transaction {
    mantle_tx: MantleTx,
    ops_proofs: Vec<serde_json::Value>,
}

#[derive(Deserialize)]
struct MantleTx {
    hash: HeaderId,
    ops: Vec<serde_json::Value>,
}

struct Fixture {
    header: Header,
    wire: Bytes,
    record: Option<Record>,
}

pub struct Block {
    pub parent: HeaderId,
    pub slot: u64,
    pub height: u64,
    pub wire: Bytes,
}

#[derive(Clone, Copy, Serialize)]
pub struct Record {
    block_id: HeaderId,
    tx_hash: HeaderId,
    op_index: usize,
}

#[derive(Serialize)]
pub struct ExpectedRecord {
    #[serde(flatten)]
    record: Record,
    status: Observation,
}

pub struct Stage {
    pub name: String,
    pub tip: HeaderId,
    pub lib: HeaderId,
    pub stored: HashSet<HeaderId>,
    pub canonical: HashSet<HeaderId>,
    pub expected_records: BTreeMap<String, ExpectedRecord>,
    pub faults: BTreeMap<String, Fault>,
}

pub struct Scenario {
    pub chain_id: String,
    pub blocks: HashMap<HeaderId, Block>,
    pub stages: Vec<Stage>,
}

impl Scenario {
    pub fn load(path: &Path) -> Result<Self> {
        let document = fs::read(path).with_context(|| format!("read {}", path.display()))?;
        let manifest: Manifest = serde_json::from_slice(&document)
            .with_context(|| format!("parse {}", path.display()))?;
        manifest
            .compile(path.parent().unwrap_or_else(|| Path::new(".")))
            .with_context(|| format!("validate {}", path.display()))
    }
}

impl Manifest {
    fn compile(self, directory: &Path) -> Result<Scenario> {
        ensure!(
            self.schema_version == 1,
            "unsupported schema_version {}",
            self.schema_version
        );
        ensure!(
            self.bedrock_commit == bedrock::COMMIT,
            "unsupported bedrock_commit {}",
            self.bedrock_commit
        );
        ensure!(
            !self.chain_id.trim().is_empty(),
            "chain_id must not be empty"
        );
        ensure!(!self.stages.is_empty(), "at least one stage is required");
        ensure!(
            self.blocks
                .values()
                .filter(|block| block.parent.is_none())
                .count()
                == 1,
            "exactly one anchor block is required"
        );

        let fixtures = self
            .blocks
            .iter()
            .map(|(name, block)| {
                ensure!(!name.trim().is_empty(), "block alias must not be empty");
                let fixture = block
                    .load(directory)
                    .with_context(|| format!("block {name}"))?;
                Ok((name.as_str(), fixture))
            })
            .collect::<Result<BTreeMap<_, _>>>()?;
        let mut ordered: Vec<_> = fixtures.iter().collect();
        ordered.sort_by_key(|(_, block)| block.header.slot);

        let mut blocks: HashMap<HeaderId, Block> = HashMap::new();
        for (&name, fixture) in ordered {
            let header = &fixture.header;
            let height = if let Some(parent_name) = &self.blocks[name].parent {
                let parent = fixtures
                    .get(parent_name.as_str())
                    .with_context(|| format!("block {name}: unknown parent {parent_name}"))?;
                ensure!(
                    header.parent_block == parent.header.id,
                    "block {name}: parent_block does not match {parent_name}"
                );
                // Strictly increasing slots also rule out cycles in the declared graph.
                ensure!(
                    parent.header.slot < header.slot,
                    "block {name}: parent slot must be smaller than child slot"
                );
                blocks[&parent.header.id]
                    .height
                    .checked_add(1)
                    .context("block height overflow")?
            } else {
                ensure!(
                    fixture.header.parent_block == fixture.header.id
                        || fixtures
                            .values()
                            .all(|block| block.header.id != header.parent_block),
                    "anchor {name}: parent_block must refer to itself or a block outside the fixture"
                );
                self.anchor_height
            };
            let previous = blocks.insert(
                header.id,
                Block {
                    parent: header.parent_block,
                    slot: header.slot,
                    height,
                    wire: fixture.wire.clone(),
                },
            );
            ensure!(
                previous.is_none(),
                "block {name}: duplicate header ID {}",
                header.id
            );
        }

        let mut stages = Vec::new();
        let mut stage_names = HashSet::new();
        let mut previous_lib = None;
        for spec in self.stages {
            ensure!(!spec.id.trim().is_empty(), "stage ID must not be empty");
            ensure!(
                stage_names.insert(spec.id.clone()),
                "duplicate stage ID {}",
                spec.id
            );
            let stage = spec
                .compile(&fixtures, &blocks, previous_lib)
                .with_context(|| format!("stage {}", spec.id))?;
            previous_lib = Some(stage.lib);
            stages.push(stage);
        }
        Ok(Scenario {
            chain_id: self.chain_id,
            blocks,
            stages,
        })
    }
}

impl BlockSpec {
    fn load(&self, directory: &Path) -> Result<Fixture> {
        let path = directory.join(&self.body);
        let bytes = fs::read(&path).with_context(|| format!("read {}", path.display()))?;
        let body: BlockBody =
            serde_json::from_slice(&bytes).with_context(|| format!("parse {}", path.display()))?;
        for tx in &body.transactions {
            ensure!(
                tx.mantle_tx.ops.len() == tx.ops_proofs.len(),
                "ops and ops_proofs lengths differ"
            );
        }
        let record = self
            .record_op
            .map(|[tx_index, op_index]| {
                let tx = body
                    .transactions
                    .get(tx_index)
                    .context("record_op transaction is missing")?;
                ensure!(
                    tx.mantle_tx.ops.get(op_index).is_some(),
                    "record_op operation is missing"
                );
                Ok(Record {
                    block_id: body.header.id,
                    tx_hash: tx.mantle_tx.hash,
                    op_index,
                })
            })
            .transpose()?;
        Ok(Fixture {
            header: body.header,
            wire: bytes.into(),
            record,
        })
    }
}

impl StageSpec {
    fn compile(
        &self,
        fixtures: &BTreeMap<&str, Fixture>,
        blocks: &HashMap<HeaderId, Block>,
        previous_lib: Option<HeaderId>,
    ) -> Result<Stage> {
        let lookup = |name: &str| {
            fixtures
                .get(name)
                .with_context(|| format!("unknown block {name}"))
        };
        let tip = lookup(&self.tip)?.header.id;
        let lib = lookup(&self.lib)?.header.id;
        let stored: HashSet<_> = self
            .stored
            .iter()
            .map(|name| Ok(lookup(name)?.header.id))
            .collect::<Result<_>>()?;
        ensure!(
            stored.len() == self.stored.len(),
            "duplicate block in stored"
        );

        let mut canonical = HashSet::new();
        let mut current = tip;
        while let Some(block) = blocks.get(&current) {
            canonical.insert(current);
            if current == block.parent {
                break;
            }
            current = block.parent;
        }
        ensure!(canonical.contains(&lib), "LIB must be an ancestor of tip");
        let lib_height = blocks[&lib].height;
        if let Some(previous) = previous_lib {
            ensure!(
                canonical.contains(&previous) && blocks[&previous].height <= lib_height,
                "previous LIB must remain in the finalized prefix"
            );
        }

        let mut expected_records = BTreeMap::new();
        for (name, status) in &self.expect {
            let record = lookup(name)?
                .record
                .with_context(|| format!("{name} has no record_op"))?;
            let expected = if !canonical.contains(&record.block_id) {
                Observation::Absent
            } else if blocks[&record.block_id].height <= lib_height {
                Observation::Finalized
            } else {
                Observation::Provisional
            };
            ensure!(
                expected == *status,
                "{name}: expected {expected:?} for this stage, got {status:?}"
            );
            expected_records.insert(
                name.clone(),
                ExpectedRecord {
                    record,
                    status: *status,
                },
            );
        }

        for (route, fault) in &self.faults {
            ensure!(
                route
                    .strip_prefix("GET ")
                    .is_some_and(|path| bedrock::READ_PATHS.contains(&path)),
                "unsupported fault route {route}"
            );
            if let Fault::Error { status, body } = fault {
                ensure!(
                    (400..=599).contains(status),
                    "{route}: fault status must be 400–599"
                );
                ensure!(
                    body.as_ref().is_none_or(|body| body.code == *status),
                    "{route}: fault body code must match HTTP status"
                );
            }
        }

        Ok(Stage {
            name: self.id.clone(),
            tip,
            lib,
            stored,
            canonical,
            expected_records,
            faults: self.faults.clone(),
        })
    }
}
