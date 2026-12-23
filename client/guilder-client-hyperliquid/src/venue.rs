//! The Hyperliquid venue client: ONE local type implementing
//! guilder-abstraction directly on top of the generated
//! exchange-collection client.
//!
//! Orphan-rule design (why not `impl GetMarketData for
//! exchange_collection_hyperliquid::Client`): that is a foreign
//! trait for a foreign type -- E0210, illegal in this crate. The
//! alternatives are (a) generated crate optionally depends on
//! guilder-abstraction and emits the impl (pollutes the generated
//! crate, converter-owned, and the generated `Client` has nowhere
//! to keep signer/budget/WS-runtime/cache state), or (b) a local
//! extension trait (does not satisfy abstraction consumers). The
//! lawful minimal pattern is (c): this single venue-client type
//! owns the generated client plus venue state and implements the
//! abstraction traits directly (traits.rs). No forwarding crate,
//! no intermediate layer: REST goes through generated
//! `get_info_or_orders`/`post_exchange`, WS through generated
//! `ws::WsClient` (runtime.rs), conversion in convert.rs, signing
//! glue in signing.rs, budgets in budget.rs.
//!
//! Generated client is typed (models/ws_models) with generated
//! x-signing signing; venue boundary converts Value<->typed models.
//! Remaining gaps: no generic GET (stats-data leaderboard
//! unreachable -- see extensions::get_leaderboard), WS `userEvents`
//! helper pins the wrong wire type (runtime.rs).

use crate::budget::{AddressRateLimiter, RestRateLimiter};
use crate::convert::{decode, MetaResponse};
use crate::runtime::{HyperliquidWsManager, WsSendRateLimiter};
use crate::signing::sign_action;
use guilder_abstraction::ExternalSigner;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, RwLock};

/// The generated under-layer, re-exported so callers can reach the
/// raw generated API (and its provenance consts) without a second
/// dependency. Pull it in, implement the trait, done.
pub use exchange_collection_hyperliquid as generated;

/// REST/WS endpoints, selectable at construction time. `Mainnet` is
/// the default; `Testnet` points at the official testnet replica.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HyperliquidNetwork {
    /// Production: api.hyperliquid.xyz
    #[default]
    Mainnet,
    /// Official testnet replica: api.hyperliquid-testnet.xyz
    Testnet,
}

impl HyperliquidNetwork {
    /// Generated-client base URL (generated methods append
    /// `/info`, `/exchange`, `/core`).
    pub fn base_url(&self) -> &'static str {
        match self {
            Self::Mainnet => "https://api.hyperliquid.xyz",
            Self::Testnet => "https://api.hyperliquid-testnet.xyz",
        }
    }
    pub fn info_url(&self) -> &'static str {
        match self {
            Self::Mainnet => "https://api.hyperliquid.xyz/info",
            Self::Testnet => "https://api.hyperliquid-testnet.xyz/info",
        }
    }
    pub fn exchange_url(&self) -> &'static str {
        match self {
            Self::Mainnet => "https://api.hyperliquid.xyz/exchange",
            Self::Testnet => "https://api.hyperliquid-testnet.xyz/exchange",
        }
    }
    pub fn ws_url(&self) -> &'static str {
        match self {
            Self::Mainnet => generated::ws::WS_SERVER_PRODUCTION,
            Self::Testnet => generated::ws::WS_SERVER_DEVELOPMENT,
        }
    }
    /// EIP-712 phantom-agent `source`: mainnet "a", testnet "b".
    pub fn eip712_source(&self) -> &'static str {
        match self {
            Self::Mainnet => "a",
            Self::Testnet => "b",
        }
    }
}

pub(crate) type AssetIndexCache =
    tokio::sync::RwLock<Option<(std::time::Instant, HashMap<String, usize>)>>;

pub struct HyperliquidClient {
    /// Generated REST client, spec-sha pinned at construction.
    pub(crate) generated: Arc<generated::Client>,
    pub(crate) network: HyperliquidNetwork,
    pub(crate) user_address: Option<String>,
    pub(crate) private_key: Option<String>,
    pub(crate) external_signer: Option<Arc<dyn ExternalSigner>>,
    pub(crate) rest_limiter: Arc<RestRateLimiter>,
    pub(crate) address_limiter: Arc<AddressRateLimiter>,
    /// Lazily spawned on first subscription (construction must not
    /// require a tokio runtime); reset on shutdown so a later
    /// subscription starts a fresh manager/connection.
    market_manager: Mutex<Option<HyperliquidWsManager>>,
    user_managers: RwLock<HashMap<String, HyperliquidWsManager>>,
    ws_send_limiter: OnceLock<WsSendRateLimiter>,
    /// Monotonic nonce source: `max(now_ms, last + 1)` via CAS so
    /// concurrent signers never reuse a nonce (HL rejects dupes).
    last_nonce: Arc<std::sync::atomic::AtomicU64>,
    /// Asset-index cache (TTL 10min): a w20 `meta` POST per
    /// order/cancel burned ~72% of the REST info budget.
    pub(crate) asset_index_cache: Arc<AssetIndexCache>,
}

impl Default for HyperliquidClient {
    fn default() -> Self {
        Self::new()
    }
}

impl HyperliquidClient {
    pub fn new() -> Self {
        Self::with_network(HyperliquidNetwork::Mainnet)
    }

    pub fn with_network(network: HyperliquidNetwork) -> Self {
        Self::build(network, None, None, None)
    }

    pub fn with_auth(user_address: impl Into<String>, private_key: String) -> Self {
        Self::with_network_and_auth(HyperliquidNetwork::Mainnet, user_address, private_key)
    }

    pub fn with_network_and_auth(
        network: HyperliquidNetwork,
        user_address: impl Into<String>,
        private_key: String,
    ) -> Self {
        Self::build(
            network,
            Some(user_address.into()),
            Some(private_key),
            None,
        )
    }

    /// Authenticated via an external signer (TPM, Secure Enclave):
    /// the private key never leaves the hardware.
    pub fn with_external_signer(
        user_address: impl Into<String>,
        signer: Arc<dyn ExternalSigner>,
    ) -> Self {
        Self::with_network_and_external_signer(
            HyperliquidNetwork::Mainnet,
            user_address,
            signer,
        )
    }

    pub fn with_network_and_external_signer(
        network: HyperliquidNetwork,
        user_address: impl Into<String>,
        signer: Arc<dyn ExternalSigner>,
    ) -> Self {
        Self::build(network, Some(user_address.into()), None, Some(signer))
    }

    fn build(
        network: HyperliquidNetwork,
        user_address: Option<String>,
        private_key: Option<String>,
        external_signer: Option<Arc<dyn ExternalSigner>>,
    ) -> Self {
        // Fail closed on spec drift: pin the generated client's
        // spec sha256 (provenance.rs carries the same pin).
        let generated = generated::Client::new(network.base_url(), Some(generated::SPEC_SHA256))
            .expect("generated client spec pin matches its own SPEC_SHA256");
        Self {
            generated: Arc::new(generated),
            network,
            user_address,
            private_key,
            external_signer,
            rest_limiter: Arc::new(RestRateLimiter::new()),
            address_limiter: Arc::new(AddressRateLimiter::new()),
            market_manager: Mutex::new(None),
            user_managers: RwLock::new(HashMap::new()),
            ws_send_limiter: OnceLock::new(),
            last_nonce: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            asset_index_cache: Arc::new(tokio::sync::RwLock::new(None)),
        }
    }

    /// The generated under-layer client (raw API + provenance).
    pub fn generated(&self) -> &generated::Client {
        &self.generated
    }

    pub fn network(&self) -> HyperliquidNetwork {
        self.network
    }

    /// Configure rate-limit budgets (rest_weight/min, address_requests).
    pub fn with_budgets(mut self, rest_weight: u32, addr_budget: u64) -> Self {
        self.rest_limiter = Arc::new(RestRateLimiter::new_with_budget(rest_weight));
        self.address_limiter = Arc::new(AddressRateLimiter::new_with_budget(addr_budget));
        self
    }

    /// REST (info) weight budget snapshot `(remaining, max, entries)`.
    pub async fn rest_budget_snapshot(&self) -> (u32, u32, usize) {
        self.rest_limiter.budget_snapshot().await
    }

    pub(crate) fn next_nonce(&self) -> u64 {
        use std::sync::atomic::Ordering;
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64;
        let mut last = self.last_nonce.load(Ordering::Relaxed);
        loop {
            let candidate = now_ms.max(last + 1);
            match self
                .last_nonce
                .compare_exchange(last, candidate, Ordering::AcqRel, Ordering::Relaxed)
            {
                Ok(_) => return candidate,
                Err(observed) => last = observed,
            }
        }
    }

    fn send_limiter(&self) -> WsSendRateLimiter {
        self.ws_send_limiter
            .get_or_init(WsSendRateLimiter::new)
            .clone()
    }

    pub(crate) fn market_manager(&self) -> HyperliquidWsManager {
        let mut slot = self.market_manager.lock().unwrap_or_else(|e| e.into_inner());
        slot.get_or_insert_with(|| {
            HyperliquidWsManager::new(
                None,
                self.send_limiter(),
                self.network.ws_url().to_string(),
            )
        })
        .clone()
    }

    pub(crate) fn shutdown_market_manager(&self) {
        let mut slot = self.market_manager.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(manager) = slot.take() {
            manager.shutdown();
        }
    }

    pub(crate) fn user_manager(&self, user_addr: String) -> HyperliquidWsManager {
        {
            let managers = self.user_managers.read().unwrap_or_else(|e| e.into_inner());
            if let Some(manager) = managers.get(&user_addr) {
                return manager.clone();
            }
        }
        let mut managers = self.user_managers.write().unwrap_or_else(|e| e.into_inner());
        managers
            .entry(user_addr.clone())
            .or_insert_with(|| {
                HyperliquidWsManager::new(
                    Some(user_addr),
                    self.send_limiter(),
                    self.network.ws_url().to_string(),
                )
            })
            .clone()
    }

    pub(crate) fn user_managers_snapshot(&self) -> Vec<(String, HyperliquidWsManager)> {
        self.user_managers
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|(addr, manager)| (addr.clone(), manager.clone()))
            .collect()
    }

    /// POST /info through the generated client, consuming `weight`
    /// from the REST budget. Fail-fast `rate_limited: ...`, no retry.
    pub(crate) async fn info_post(
        &self,
        body: Value,
        weight: u32,
        call: &str,
    ) -> Result<Value, String> {
        self.rest_limiter.acquire(weight).await.map_err(|e| {
            format!(
                "rate_limited: info_post ({call}) budget exhausted, retry_after_ms={}",
                e.retry_after.as_millis()
            )
        })?;
        // Typed request validation, raw response passthrough: the
        // scored typed response union loses fields when spec schema
        // diverges from wire (metaAndAssetCtxs tuple vs object,
        // szDecimals dropped 2026-12-23). Venue decoders own shape.
        let req: generated::models::GetInfoOrOrdersRequest =
            serde_json::from_value(body).map_err(|e| format!("typed info request: {e}"))?;
        let body = serde_json::to_value(&req).map_err(|e| format!("typed info request: {e}"))?;
        self.generated.request_raw("POST", "/info", Some(&body)).await
            .map_err(|e| generated_error(call, &e, &self.rest_limiter))
    }

    /// Paced /info POST for indexer extensions: queues at the hard
    /// weight/min budget instead of failing fast; 429 counted.
    pub(crate) async fn info_post_paced(
        &self,
        body: Value,
        weight: u32,
        call: &str,
    ) -> Result<Value, String> {
        self.rest_limiter.acquire_paced(weight).await;
        // Typed request validation, raw response passthrough: the
        // scored typed response union loses fields when spec schema
        // diverges from wire (metaAndAssetCtxs tuple vs object,
        // szDecimals dropped 2026-12-23). Venue decoders own shape.
        let req: generated::models::GetInfoOrOrdersRequest =
            serde_json::from_value(body).map_err(|e| format!("typed info request: {e}"))?;
        let body = serde_json::to_value(&req).map_err(|e| format!("typed info request: {e}"))?;
        self.generated.request_raw("POST", "/info", Some(&body)).await
            .map_err(|e| generated_error(call, &e, &self.rest_limiter))
    }

    /// POST /exchange through the generated client (signed payload
    /// already built by signing.rs / traits.rs).
    pub(crate) async fn exchange_post(&self, payload: Value) -> Result<Value, String> {
        let req: generated::models::PostExchangeRequest =
            serde_json::from_value(payload).map_err(|e| format!("typed exchange request: {e}"))?;
        let payload = serde_json::to_value(&req).map_err(|e| format!("typed exchange request: {e}"))?;
        let body = self.generated.request_raw("POST", "/exchange", Some(&payload)).await
            .map_err(|e| generated_error("exchange", &e, &self.rest_limiter))?;
        if body["status"].as_str() == Some("err") {
            return Err(body["response"]
                .as_str()
                .unwrap_or("unknown error")
                .to_string());
        }
        Ok(body)
    }

    pub(crate) fn require_user_address(&self) -> Result<String, String> {
        self.user_address
            .clone()
            .ok_or_else(|| "user address required: use HyperliquidClient::with_auth".to_string())
    }

    pub(crate) fn require_private_key(&self) -> Result<Option<&str>, String> {
        if self.external_signer.is_some() {
            return Ok(None);
        }
        self.private_key.as_deref().map(Some).ok_or_else(|| {
            "private key or external signer required: use with_auth or with_external_signer"
                .to_string()
        })
    }

    /// Cache-first asset index lookup (TTL 10min, refetch on miss).
    pub(crate) async fn asset_index_lookup(&self, symbol: &str) -> Result<usize, String> {
        const UNIVERSE_TTL: std::time::Duration = std::time::Duration::from_secs(600);
        {
            let cache = self.asset_index_cache.read().await;
            if let Some((at, map)) = cache.as_ref() {
                if at.elapsed() < UNIVERSE_TTL {
                    if let Some(idx) = map.get(symbol) {
                        return Ok(*idx);
                    }
                }
            }
        }
        let resp = self
            .info_post(serde_json::json!({"type": "meta"}), 20, "get_asset_index")
            .await?;
        let meta: MetaResponse = decode(resp)?;
        let map: HashMap<String, usize> = meta
            .universe
            .iter()
            .enumerate()
            .map(|(i, a)| (a.name.clone(), i))
            .collect();
        let idx = map
            .get(symbol)
            .copied()
            .ok_or_else(|| format!("symbol {} not found", symbol))?;
        *self.asset_index_cache.write().await = Some((std::time::Instant::now(), map));
        Ok(idx)
    }

    pub(crate) async fn get_asset_index(&self, symbol: &str) -> Result<usize, String> {
        self.asset_index_lookup(symbol).await
    }

    pub(crate) async fn submit_signed_action(
        &self,
        action: Value,
        vault_address: Option<&str>,
    ) -> Result<Value, String> {
        let private_key = self.require_private_key()?;
        let nonce = self.next_nonce();
        let (r, s, v) = sign_action(
            private_key,
            self.external_signer.as_ref(),
            &action,
            vault_address,
            nonce,
            self.network.eip712_source(),
        )
        .await?;
        let payload = serde_json::json!({
            "action": action,
            "nonce": nonce,
            "signature": {"r": r, "s": s, "v": v},
            "vaultAddress": null,
            "expiresAfter": null
        });
        self.rest_limiter.acquire(1).await.map_err(|e| {
            format!(
                "rate_limited: rest_weight exhausted, retry_after_ms={}",
                e.retry_after.as_millis()
            )
        })?;
        self.address_limiter.acquire(1, false).await.map_err(|e| {
            format!(
                "rate_limited: address quota exhausted, retry_after_ms={}",
                e.retry_after.as_millis()
            )
        })?;
        self.exchange_post(payload).await
    }
}

/// Map a generated-client error to the venue error-string contract:
/// 429 is recorded + surfaced as `http_429 <call>` (paced callers
/// count it); other HTTP errors keep status + raw body.
fn generated_error(call: &str, e: &generated::Error, limiter: &RestRateLimiter) -> String {
    match e {
        generated::Error::Api { status: 429, .. } => {
            limiter.record_http_429();
            format!("http_429 {call}")
        }
        generated::Error::Api { status, body } => format!("{call} HTTP {status}: {body}"),
        other => format!("{call}: {other}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::convert::inbound_from_value;
    use crate::runtime::HyperliquidSubscription;

    #[test]
    fn generated_client_pinned_and_reexported() {
        let client = HyperliquidClient::with_network(HyperliquidNetwork::Testnet);
        assert_eq!(client.generated().base_url(), "https://api.hyperliquid-testnet.xyz");
        assert_eq!(generated::OPERATION_COUNT, 3);
        assert_eq!(client.network(), HyperliquidNetwork::Testnet);
    }

    #[test]
    fn user_events_payload_uses_live_wire_type() {
        // Generated helper pins `userEvents`; live wire is `user`.
        let sub = HyperliquidSubscription::UserEvents {
            user_addr: "0xabc".to_string(),
        };
        assert_eq!(sub.label(), "user:0xabc");
    }

    #[test]
    fn inbound_from_generated_value() {
        let msg = inbound_from_value(serde_json::json!({
            "channel": "l2Book",
            "data": {"coin": "BTC", "levels": [[{"px": "1", "sz": "2"}], [{"px": "3", "sz": "4"}]], "time": 7}
        }))
        .expect("l2Book envelope");
        let snap = msg.as_l2_snapshot().expect("snapshot");
        assert_eq!(snap.symbol, "BTC");
        assert_eq!(snap.sequence, 7);
        assert!(inbound_from_value(serde_json::json!({"nope": 1})).is_err());
    }
}
