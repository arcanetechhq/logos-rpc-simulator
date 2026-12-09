use std::{fmt, str::FromStr};

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

pub const COMMIT: &str = "db43fdf417706816338b661916cb9a30507259bf";
pub const VERSION_JSON: &str = include_str!("../fixtures/bedrock/0.4.2/version.json");
pub const HEADERS_LIMIT: usize = 512;

pub const INFO: &str = "/cryptarchia/info";
pub const HEADERS: &str = "/cryptarchia/headers";
pub const BLOCK: &str = "/cryptarchia/blocks/{id}";
pub const VERSION: &str = "/version";
pub const CHAIN_ID: &str = "/chain/id";
pub const READ_PATHS: [&str; 5] = [INFO, HEADERS, BLOCK, VERSION, CHAIN_ID];

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct HeaderId([u8; 32]);

impl fmt::Display for HeaderId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&const_hex::encode(self.0))
    }
}

impl Serialize for HeaderId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl FromStr for HeaderId {
    type Err = String;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let input = input.strip_prefix("0x").unwrap_or(input);
        if input.len() != 64 {
            return Err(format!("expected 32 bytes, got {}", input.len() / 2));
        }
        const_hex::decode_to_array(input)
            .map(Self)
            .map_err(|error| error.to_string())
    }
}

impl<'de> Deserialize<'de> for HeaderId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?
            .parse()
            .map_err(de::Error::custom)
    }
}
