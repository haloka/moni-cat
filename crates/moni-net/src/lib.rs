//! 动物园的联网部分。接口见 buildplay 仓库的 `docs/zoo-protocol.md`，做法见 `docs/zoo/README.md`。
//!
//! - `hub`：和 imehub 说话：加入、成员名单、战绩、榜。
//! - `mesh`：照名单和每个人直连（mini-sdr）。
//! - `session`：把两边合起来，给界面用。

mod files;
pub mod hub;
mod mesh;
pub mod session;
pub mod slip;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sdr_crypto::DeviceIdentity;

pub fn encode(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn decode(text: &str) -> Option<Vec<u8>> {
    URL_SAFE_NO_PAD.decode(text).ok()
}

/// 这只宠物的钥匙，由 32 字节种子得出。和输入法的设备钥匙没有关系。
pub struct Keys(pub(crate) DeviceIdentity);

impl Keys {
    /// 没有种子就生成一把新的。
    pub fn new(seed: Option<&[u8]>) -> Result<Self, String> {
        let made = match seed {
            Some(seed) => DeviceIdentity::from_seed_slice(seed),
            None => DeviceIdentity::generate(),
        };
        made.map(Self).map_err(|e| e.to_string())
    }

    pub fn seed(&self) -> [u8; 32] {
        *self.0.seed()
    }

    fn fingerprint(&self) -> String {
        sdr_crypto::encode_hex(&self.0.fingerprint_sha384())
    }
}
