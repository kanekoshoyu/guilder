//! Venue WS runtime: reconnect / heartbeat / idle watchdog /
//! resync-by-replay / subscription refcount+fanout / bounded
//! broadcast backpressure (lagged receivers get an explicit error,
//! never silent loss) / send pacing. Transport is ONLY the
//! generated `exchange_collection_hyperliquid::ws::WsClient`
//! (connect/subscribe_*/ping/next_event/close); no handwritten
//! tungstenite transport remains. One manager = one generated WS
//! connection, multiplexing subscriptions (HL 1000-topic budget is
//! per connection set, so per-subscription connections would blow it).
use crate::convert::{
    inbound_from_value, HyperliquidWsInboundMessage, HyperliquidWsSubscriptionResponse,
};
use exchange_collection_hyperliquid::ws::{WsClient, WS_SPEC_SHA256};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio::time::{self, Duration as TokioDuration};
use tracing::{debug, warn};

const HEARTBEAT_INTERVAL: TokioDuration = TokioDuration::from_secs(25);
const IDLE_WATCHDOG_INTERVAL: TokioDuration = TokioDuration::from_secs(5);
const MAX_IDLE_BEFORE_RECONNECT: TokioDuration = TokioDuration::from_secs(40);
const BACKOFF_MAX_SECS: u64 = 30;
const SEND_SPACING: TokioDuration = TokioDuration::from_millis(40);
const FANOUT_CAPACITY: usize = 1024;
/// Grace period after unsubscribe during which messages for that coin are silently dropped.
const UNSUBSCRIBE_GRACE_PERIOD: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, Hash, Eq, PartialEq)]
pub(crate) enum HyperliquidSubscription {
    L2Book { coin: String, n_sig_figs: Option<u8> },
    Trades { coin: String },
    Candle { coin: String, interval: String },
    ActiveAssetCtx { coin: String },
    UserEvents { user_addr: String },
    OrderUpdates { user_addr: String },
    NonFundingLedger { user_addr: String },
}

impl HyperliquidSubscription {
    pub(crate) fn label(&self) -> String {
        match self {
            Self::L2Book { coin, n_sig_figs } => match n_sig_figs {
                Some(nsf) => format!("l2Book:{coin}:nsf{nsf}"),
                None => format!("l2Book:{coin}"),
            },
            Self::Trades { coin } => format!("trades:{coin}"),
            Self::Candle { coin, interval } => format!("candle:{coin}:{interval}"),
            Self::ActiveAssetCtx { coin } => format!("activeAssetCtx:{coin}"),
            Self::UserEvents { user_addr } => format!("user:{user_addr}"),
            Self::OrderUpdates { user_addr } => format!("orderUpdates:{user_addr}"),
            Self::NonFundingLedger { user_addr } => {
                format!("userNonFundingLedgerUpdates:{user_addr}")
            }
        }
    }

    /// Subscribe via the generated per-channel helper (type pinned
    /// from spec), except user-events: the generated helper pins
    /// type `userEvents` while the live venue wire type is `user`
    /// (handwritten client, live-proven) -- spec/converter gap, so
    /// that one goes through generated generic `subscribe` with the
    /// correct payload until the spec is fixed.
    pub(crate) async fn subscribe_on(&self, ws: &mut WsClient) -> Result<(), String> {
        let payload = self.subscription_payload();
        // Typed helpers require the pinned `type` field in the model.
        let arg = payload.clone();
        let r = match self {
            Self::L2Book { .. } => ws.subscribe_l2_book(serde_json::from_value(arg.clone()).map_err(|e| e.to_string())?).await,
            Self::Trades { .. } => ws.subscribe_trades(serde_json::from_value(arg.clone()).map_err(|e| e.to_string())?).await,
            Self::Candle { .. } => ws.subscribe_candle(serde_json::from_value(arg.clone()).map_err(|e| e.to_string())?).await,
            Self::ActiveAssetCtx { .. } => ws.subscribe_active_asset_ctx(serde_json::from_value(arg.clone()).map_err(|e| e.to_string())?).await,
            Self::UserEvents { .. } => ws.subscribe(payload).await,
            Self::OrderUpdates { .. } => ws.subscribe_order_updates(serde_json::from_value(arg.clone()).map_err(|e| e.to_string())?).await,
            Self::NonFundingLedger { .. } => {
                ws.subscribe_user_non_funding_ledger_updates(serde_json::from_value(arg.clone()).map_err(|e| e.to_string())?).await
            }
        };
        r.map_err(|e| e.to_string())
    }

    pub(crate) async fn unsubscribe_on(&self, ws: &mut WsClient) -> Result<(), String> {
        let payload = self.subscription_payload();
        let mut arg = payload.clone();
        if let Some(obj) = arg.as_object_mut() { obj.remove("type"); }
        let r = match self {
            Self::L2Book { .. } => ws.unsubscribe_l2_book(serde_json::from_value(arg.clone()).map_err(|e| e.to_string())?).await,
            Self::Trades { .. } => ws.unsubscribe_trades(serde_json::from_value(arg.clone()).map_err(|e| e.to_string())?).await,
            Self::Candle { .. } => ws.unsubscribe_candle(serde_json::from_value(arg.clone()).map_err(|e| e.to_string())?).await,
            Self::ActiveAssetCtx { .. } => ws.unsubscribe_active_asset_ctx(serde_json::from_value(arg.clone()).map_err(|e| e.to_string())?).await,
            Self::UserEvents { .. } => ws.unsubscribe(payload).await,
            Self::OrderUpdates { .. } => ws.unsubscribe_order_updates(serde_json::from_value(arg.clone()).map_err(|e| e.to_string())?).await,
            Self::NonFundingLedger { .. } => {
                ws.unsubscribe_user_non_funding_ledger_updates(serde_json::from_value(arg.clone()).map_err(|e| e.to_string())?).await
            }
        };
        r.map_err(|e| e.to_string())
    }

    fn subscription_payload(&self) -> serde_json::Value {
        match self {
            Self::L2Book { coin, n_sig_figs } => {
                // fast:true — venue default l2Book is now slow (~13s gaps
                // measured 2026-12-23); fast restores sub-second updates.
                let mut sub = serde_json::json!({"type": "l2Book", "coin": coin, "fast": true});
                if let Some(nsf) = n_sig_figs {
                    sub["nSigFigs"] = serde_json::json!(nsf);
                }
                sub
            }
            Self::Trades { coin } => serde_json::json!({"type": "trades", "coin": coin}),
            Self::Candle { coin, interval } => {
                serde_json::json!({"type": "candle", "coin": coin, "interval": interval})
            }
            Self::ActiveAssetCtx { coin } => {
                serde_json::json!({"type": "activeAssetCtx", "coin": coin})
            }
            Self::UserEvents { user_addr } => {
                serde_json::json!({"type": "user", "user": user_addr})
            }
            Self::OrderUpdates { user_addr } => {
                serde_json::json!({"type": "orderUpdates", "user": user_addr})
            }
            Self::NonFundingLedger { user_addr } => {
                serde_json::json!({"type": "userNonFundingLedgerUpdates", "user": user_addr})
            }
        }
    }

    /// Returns the coin/user symbol for this subscription, used for tracking
    /// recent unsubscriptions so in-flight messages are silently dropped.
    fn unsubscribe_symbol(&self) -> Option<String> {
        match self {
            Self::L2Book { coin, .. }
            | Self::Trades { coin }
            | Self::Candle { coin, .. }
            | Self::ActiveAssetCtx { coin } => Some(coin.clone()),
            Self::UserEvents { user_addr }
            | Self::OrderUpdates { user_addr }
            | Self::NonFundingLedger { user_addr } => Some(user_addr.clone()),
        }
    }

    fn matches_message(&self, msg: &HyperliquidWsInboundMessage, manager_user: Option<&str>) -> bool {
        match (self, msg) {
            (Self::L2Book { coin, .. }, HyperliquidWsInboundMessage::L2Book(book)) => book.coin == *coin,
            (Self::Trades { coin }, HyperliquidWsInboundMessage::Trades(trades)) => {
                trades.first().map(|trade| trade.coin.as_str()) == Some(coin.as_str())
            }
            (Self::Candle { coin, interval }, HyperliquidWsInboundMessage::Candle(data)) => {
                data.get("s").and_then(|s| s.as_str()) == Some(coin.as_str())
                    && data.get("i").and_then(|i| i.as_str()) == Some(interval.as_str())
            }
            (Self::ActiveAssetCtx { coin }, HyperliquidWsInboundMessage::ActiveAssetCtx(ctx)) => {
                ctx.coin == *coin
            }
            (Self::UserEvents { user_addr }, HyperliquidWsInboundMessage::User(_)) => {
                Some(user_addr.as_str()) == manager_user
            }
            (Self::OrderUpdates { user_addr }, HyperliquidWsInboundMessage::OrderUpdates(_)) => {
                Some(user_addr.as_str()) == manager_user
            }
            (
                Self::NonFundingLedger { user_addr },
                HyperliquidWsInboundMessage::NonFundingLedger(_),
            ) => Some(user_addr.as_str()) == manager_user,
            (expected, HyperliquidWsInboundMessage::SubscriptionResponse(resp)) => {
                subscription_from_response(resp).as_ref() == Some(expected)
            }
            _ => false,
        }
    }
}

fn subscription_from_response(
    resp: &HyperliquidWsSubscriptionResponse,
) -> Option<HyperliquidSubscription> {
    match resp.subscription.get("type")?.as_str()? {
        "l2Book" => Some(HyperliquidSubscription::L2Book {
            coin: resp.subscription.get("coin")?.as_str()?.to_string(),
            n_sig_figs: resp
                .subscription
                .get("nSigFigs")
                .and_then(|v| v.as_u64())
                .and_then(|v| u8::try_from(v).ok()),
        }),
        "trades" => Some(HyperliquidSubscription::Trades {
            coin: resp.subscription.get("coin")?.as_str()?.to_string(),
        }),
        "candle" => Some(HyperliquidSubscription::Candle {
            coin: resp.subscription.get("coin")?.as_str()?.to_string(),
            interval: resp.subscription.get("interval")?.as_str()?.to_string(),
        }),
        "activeAssetCtx" => Some(HyperliquidSubscription::ActiveAssetCtx {
            coin: resp.subscription.get("coin")?.as_str()?.to_string(),
        }),
        "user" => Some(HyperliquidSubscription::UserEvents {
            user_addr: resp.subscription.get("user")?.as_str()?.to_string(),
        }),
        "orderUpdates" => Some(HyperliquidSubscription::OrderUpdates {
            user_addr: resp.subscription.get("user")?.as_str()?.to_string(),
        }),
        "userNonFundingLedgerUpdates" => Some(HyperliquidSubscription::NonFundingLedger {
            user_addr: resp.subscription.get("user")?.as_str()?.to_string(),
        }),
        _ => None,
    }
}

#[derive(Clone)]
pub(crate) struct WsSendRateLimiter {
    request_tx: mpsc::UnboundedSender<oneshot::Sender<()>>,
}

impl WsSendRateLimiter {
    pub(crate) fn new() -> Self {
        let (request_tx, mut request_rx) = mpsc::unbounded_channel::<oneshot::Sender<()>>();

        tokio::spawn(async move {
            while let Some(reply_tx) = request_rx.recv().await {
                let _ = reply_tx.send(());
                time::sleep(SEND_SPACING).await;
            }
        });

        Self { request_tx }
    }

    async fn acquire(&self) -> Result<(), String> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.request_tx
            .send(reply_tx)
            .map_err(|_| "WS send rate limiter is not running".to_string())?;
        reply_rx
            .await
            .map_err(|_| "WS send rate limiter dropped permit".to_string())
    }
}

#[derive(Clone)]
pub(crate) struct HyperliquidWsManager {
    cmd_tx: mpsc::UnboundedSender<ManagerCommand>,
}

struct ManagedSubscription {
    ref_count: usize,
    sender: broadcast::Sender<Result<HyperliquidWsInboundMessage, String>>,
    window_messages: u64,
    total_messages: u64,
}

/// Special error message sent to all subscribers during graceful shutdown.
/// Sync loops detect this and exit immediately without reconnecting.
pub const SHUTDOWN_MARKER: &str = "__orderbook_shutting_down__";

enum ManagerCommand {
    Acquire {
        subscription: HyperliquidSubscription,
        response_tx: oneshot::Sender<broadcast::Receiver<Result<HyperliquidWsInboundMessage, String>>>,
    },
    Release {
        subscription: HyperliquidSubscription,
    },
    /// Graceful shutdown: close all broadcast channels so subscribers exit
    /// without attempting to reconnect. The manager task exits after this.
    Shutdown,
}

impl HyperliquidWsManager {
    pub(crate) fn new(
        user_addr: Option<String>,
        send_limiter: WsSendRateLimiter,
        ws_url: String,
    ) -> Self {
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        tokio::spawn(run_manager(cmd_rx, user_addr, send_limiter, ws_url));
        Self { cmd_tx }
    }

    pub(crate) async fn subscribe(
        &self,
        subscription: HyperliquidSubscription,
    ) -> Result<broadcast::Receiver<Result<HyperliquidWsInboundMessage, String>>, String> {
        let (response_tx, response_rx) = oneshot::channel();
        self.cmd_tx
            .send(ManagerCommand::Acquire {
                subscription,
                response_tx,
            })
            .map_err(|_| "websocket manager is not running".to_string())?;
        response_rx
            .await
            .map_err(|_| "websocket manager dropped subscribe request".to_string())
    }

    pub(crate) fn unsubscribe(&self, subscription: HyperliquidSubscription) {
        let _ = self.cmd_tx.send(ManagerCommand::Release { subscription });
    }

    /// Unsubscribe all subscriptions that match the given coin/user symbol.
    /// Used by bridges during shutdown to cleanly drain subscriptions before exiting.
    pub(crate) fn unsubscribe_by_coin(&self, coin: &str) {
        // We can't inspect the manager's subscription map from here, so we
        // send a dedicated command. But for now, the bridge knows its own
        // subscriptions and calls `unsubscribe` per-subscription. This method
        // is a convenience for the case where we know the coin but not the
        // exact subscription type (e.g. L2Book vs Trades vs ActiveAssetCtx).
        // We send Release for all known subscription variants for this coin.
        let variants = vec![
            HyperliquidSubscription::L2Book { coin: coin.to_string(), n_sig_figs: None },
            HyperliquidSubscription::Trades { coin: coin.to_string() },
            HyperliquidSubscription::ActiveAssetCtx { coin: coin.to_string() },
        ];
        for sub in variants {
            let _ = self.cmd_tx.send(ManagerCommand::Release { subscription: sub });
        }
    }

    /// Unsubscribe all user-related subscriptions for a given user address.
    pub(crate) fn unsubscribe_user(&self, user_addr: &str) {
        let variants = vec![
            HyperliquidSubscription::UserEvents { user_addr: user_addr.to_string() },
            HyperliquidSubscription::OrderUpdates { user_addr: user_addr.to_string() },
            HyperliquidSubscription::NonFundingLedger { user_addr: user_addr.to_string() },
        ];
        for sub in variants {
            let _ = self.cmd_tx.send(ManagerCommand::Release { subscription: sub });
        }
    }

    /// Graceful shutdown: close all broadcast channels with a shutdown marker
    /// so subscribers exit immediately without reconnecting.
    /// The manager task will process this command, close all subscriptions,
    /// and then exit.
    pub(crate) fn shutdown(&self) {
        let _ = self.cmd_tx.send(ManagerCommand::Shutdown);
    }
}

async fn run_manager(
    mut cmd_rx: mpsc::UnboundedReceiver<ManagerCommand>,
    user_addr: Option<String>,
    send_limiter: WsSendRateLimiter,
    ws_url: String,
) {
    let mut ws: Option<WsClient> = None;
    let mut subscriptions: HashMap<HyperliquidSubscription, ManagedSubscription> = HashMap::new();
    // Coins recently unsubscribed — messages for these during grace period are silently dropped.
    let mut unsubscribed_coins: HashMap<String, Instant> = HashMap::new();
    let mut backoff_secs = 1_u64;
    let mut rejections: u32 = 0;
    let mut last_rejection: Option<Instant> = None;

    loop {
        // Clean up expired unsubscribe entries on each outer loop iteration.
        unsubscribed_coins.retain(|_, since| since.elapsed() < UNSUBSCRIBE_GRACE_PERIOD);

        while subscriptions.is_empty() {
            let Some(cmd) = cmd_rx.recv().await else {
                return;
            };
            if handle_command(
                cmd,
                &mut subscriptions,
                &mut unsubscribed_coins,
                &mut ws,
                &send_limiter,
            )
            .await
            {
                return;
            }
        }

        match WsClient::connect(&ws_url, Some(WS_SPEC_SHA256)).await {
            Ok(connected) => ws = Some(connected),
            Err(err) => {
                debug!(error = %err, "WS connect failed, backing off");
                time::sleep(Duration::from_secs(backoff_secs)).await;
                backoff_secs = (backoff_secs * 2).min(BACKOFF_MAX_SECS);
                continue;
            }
        }


        if let Err(err) = replay_subscriptions(&mut ws, &subscriptions, &send_limiter).await {
            debug!(error = %err, "WS replay failed, reconnecting");
            close_ws(&mut ws).await;
            time::sleep(Duration::from_secs(backoff_secs)).await;
            backoff_secs = (backoff_secs * 2).min(BACKOFF_MAX_SECS);
            continue;
        }

        backoff_secs = 1;
        let mut heartbeat = time::interval(HEARTBEAT_INTERVAL);
        heartbeat.set_missed_tick_behavior(time::MissedTickBehavior::Delay);
        let mut idle_watchdog = time::interval(IDLE_WATCHDOG_INTERVAL);
        idle_watchdog.set_missed_tick_behavior(time::MissedTickBehavior::Skip);
        let mut last_inbound_activity = Instant::now();

        loop {
            tokio::select! {
                maybe_cmd = cmd_rx.recv() => {
                    let Some(cmd) = maybe_cmd else {
                        close_ws(&mut ws).await;
                        return;
                    };
                    if handle_command(
                        cmd,
                        &mut subscriptions,
                        &mut unsubscribed_coins,
                        &mut ws,
                        &send_limiter,
                    )
                    .await
                    {
                        return;
                    }
                    if subscriptions.is_empty() {
                        close_ws(&mut ws).await;
                        break;
                    }
                }
                _ = heartbeat.tick() => {
                    if let Err(err) = ping_ws(&mut ws, &send_limiter).await {
                        debug!(error = %err, "WS heartbeat failed, reconnecting");
                        fanout_error(&subscriptions, WS_RECONNECTING_MARKER.to_string());
                        close_ws(&mut ws).await;
                        break;
                    }
                }
                _ = idle_watchdog.tick() => {
                    let idle_for = last_inbound_activity.elapsed();
                    if idle_for >= MAX_IDLE_BEFORE_RECONNECT {
                        debug!(
                            idle_for_ms = idle_for.as_millis(),
                            "WS idle watchdog triggered, reconnecting"
                        );
                        fanout_error(&subscriptions, WS_RECONNECTING_MARKER.to_string());
                        close_ws(&mut ws).await;
                        break;
                    }
                }
                inbound = next_inbound(&mut ws) => {
                    match inbound {
                        Some(Ok(HyperliquidWsInboundMessage::Pong)) => {
                            last_inbound_activity = Instant::now();
                        }
                        Some(Ok(msg)) => {
                            last_inbound_activity = Instant::now();
                            if dispatch_message(&mut subscriptions, &unsubscribed_coins, &msg, user_addr.as_deref()) {
                                fanout_error(&subscriptions, WS_RECONNECTING_MARKER.to_string());
                                close_ws(&mut ws).await;
                                let delay = rejection_backoff(rejections);
                                rejections = rejections.saturating_add(1);
                                last_rejection = Some(Instant::now());
                                debug!(delay_secs = delay.as_secs(), "WS subscribe rejection; waiting for venue reap before replay");
                                time::sleep(delay).await;
                                break;
                            }
                            // Reset only after sustained clean inbound:
                            // during replay some subs succeed while
                            // others are rejected; resetting on any Ok
                            // would pin the reap delay at 5s forever.
                            if last_rejection.is_some_and(|t| t.elapsed() > Duration::from_secs(60)) {
                                rejections = 0;
                                last_rejection = None;
                            }
                        }
                        Some(Err(err)) => {
                            debug!(error = %err, "WS recv error, reconnecting");
                            fanout_error(&subscriptions, WS_RECONNECTING_MARKER.to_string());
                            close_ws(&mut ws).await;
                            break;
                        }
                        None => {
                            debug!("WS stream ended, reconnecting");
                            fanout_error(&subscriptions, WS_RECONNECTING_MARKER.to_string());
                            close_ws(&mut ws).await;
                            break;
                        }
                    }
                }
            }
        }
    }
}

async fn handle_command(
    cmd: ManagerCommand,
    subscriptions: &mut HashMap<HyperliquidSubscription, ManagedSubscription>,
    unsubscribed_coins: &mut HashMap<String, Instant>,
    ws: &mut Option<WsClient>,
    send_limiter: &WsSendRateLimiter,
) -> bool {
    match cmd {
        ManagerCommand::Acquire {
            subscription,
            response_tx,
        } => {
            if let Some(managed) = subscriptions.get_mut(&subscription) {
                managed.ref_count += 1;
                let _ = response_tx.send(managed.sender.subscribe());
                return false;
            }

            let (sender, receiver) = broadcast::channel(FANOUT_CAPACITY);
            subscriptions.insert(
                subscription.clone(),
                ManagedSubscription {
                    ref_count: 1,
                    sender,
                    window_messages: 0,
                    total_messages: 0,
                },
            );
            let _ = response_tx.send(receiver);

            if let Some(ws) = ws.as_mut() {
                if let Err(err) =
                    subscribe_with_limit(ws, &subscription, send_limiter).await
                {
                    if let Some(managed) = subscriptions.get(&subscription) {
                        let _ = managed.sender.send(Err(format!(
                            "failed to subscribe {:?}: {err}",
                            subscription
                        )));
                    }
                }
            }
        }
        ManagerCommand::Release { subscription } => {
            let remove = match subscriptions.get_mut(&subscription) {
                Some(managed) if managed.ref_count > 1 => {
                    managed.ref_count -= 1;
                    false
                }
                Some(_) => true,
                None => false,
            };

            if remove {
                // Track the coin(s) this subscription was for so in-flight messages
                // during shutdown don't trigger spurious warnings.
                if let Some(coin) = subscription.unsubscribe_symbol() {
                    unsubscribed_coins.insert(coin, Instant::now());
                }

                subscriptions.remove(&subscription);
                if let Some(ws) = ws.as_mut() {
                    if let Err(err) =
                        unsubscribe_with_limit(ws, &subscription, send_limiter).await
                    {
                        warn!(error = %err, subscription = ?subscription, "WS unsubscribe failed");
                    }
                }
            }
        }
        ManagerCommand::Shutdown => {
            // Close all broadcast channels with a shutdown marker so subscribers
            // exit immediately without attempting to reconnect.
            for (sub, managed) in subscriptions.drain() {
                if let Some(coin) = sub.unsubscribe_symbol() {
                    unsubscribed_coins.insert(coin, Instant::now());
                }
                let _ = managed.sender.send(Err(SHUTDOWN_MARKER.to_string()));
            }
            close_ws(ws).await;
            return true;
        }
    }
    false
}

async fn replay_subscriptions(
    ws: &mut Option<WsClient>,
    subscriptions: &HashMap<HyperliquidSubscription, ManagedSubscription>,
    send_limiter: &WsSendRateLimiter,
) -> Result<(), String> {
    let ws = ws.as_mut().ok_or("websocket not connected")?;
    for subscription in subscriptions.keys() {
        send_limiter.acquire().await?;
        subscription.subscribe_on(ws).await?;
    }
    Ok(())
}

async fn subscribe_with_limit(
    ws: &mut WsClient,
    subscription: &HyperliquidSubscription,
    send_limiter: &WsSendRateLimiter,
) -> Result<(), String> {
    send_limiter.acquire().await?;
    subscription.subscribe_on(ws).await
}

async fn unsubscribe_with_limit(
    ws: &mut WsClient,
    subscription: &HyperliquidSubscription,
    send_limiter: &WsSendRateLimiter,
) -> Result<(), String> {
    send_limiter.acquire().await?;
    subscription.unsubscribe_on(ws).await
}

async fn ping_ws(
    ws: &mut Option<WsClient>,
    send_limiter: &WsSendRateLimiter,
) -> Result<(), String> {
    send_limiter.acquire().await?;
    let ws = ws.as_mut().ok_or("websocket not connected")?;
    ws.ping().await.map_err(|e| e.to_string())
}

async fn close_ws(ws: &mut Option<WsClient>) {
    if let Some(mut ws) = ws.take() {
        let _ = time::timeout(Duration::from_secs(5), ws.close()).await;
    }
}

/// Next typed inbound message from the generated WS client.
/// `None` = connection ended/closed; parse failures are errors
/// (manager reconnects), matching the old transport semantics.
async fn next_inbound(
    ws: &mut Option<WsClient>,
) -> Option<Result<HyperliquidWsInboundMessage, String>> {
    let ws = ws.as_mut()?;
    match ws.next_event_raw().await {
        Ok(Some(value)) => Some(inbound_from_value(value)),
        Ok(None) => None,
        Err(e) => Some(Err(e.to_string())),
    }
}

fn dispatch_message(
    subscriptions: &mut HashMap<HyperliquidSubscription, ManagedSubscription>,
    unsubscribed_coins: &HashMap<String, Instant>,
    msg: &HyperliquidWsInboundMessage,
    manager_user: Option<&str>,
) -> bool {
    if is_subscribe_rejection(msg) {
        warn!("WS subscribe rejected by venue (channel cap); reconnecting after reap delay");
        return true;
    }
    match msg {
        HyperliquidWsInboundMessage::SubscriptionResponse(resp) => {
            if let Some(subscription) = subscription_from_response(resp) {
                if let Some(managed) = subscriptions.get(&subscription) {
                    if !resp.success.unwrap_or(true) {
                        let _ = managed.sender.send(Err(format!(
                            "subscription rejected: {:?}",
                            subscription
                        )));
                    }
                }
            }
        }
        HyperliquidWsInboundMessage::Unknown { channel, data } => {
            // Include a truncated payload so venue error frames (channel
            // "error") carry their rejection reason — without it the warn is
            // undiagnosable (albatross 09-27: {"channel":"error"} with no body).
            let payload = data.to_string();
            let payload = if payload.len() > 300 {
                let mut cut = String::from(&payload[..300]);
                cut.push('…');
                cut
            } else {
                payload
            };
            warn!(channel = %channel, payload = %payload, "WS message ignored as unknown");
        }
        _ => {
            let mut matched = 0usize;
            for (subscription, managed) in subscriptions.iter_mut() {
                if subscription.matches_message(msg, manager_user) {
                    matched += 1;
                    managed.window_messages += 1;
                    managed.total_messages += 1;
                    let _ = managed.sender.send(Ok(msg.clone()));
                }
            }
            if matched == 0 {
                // Check if this message belongs to a recently unsubscribed coin.
                // In-flight messages during the grace period are silently dropped.
                let sym = message_symbol(msg);
                let recently_unsubscribed = sym
                    .as_ref()
                    .map(|s| {
                        unsubscribed_coins
                            .get(s)
                            .is_some_and(|since| since.elapsed() < UNSUBSCRIBE_GRACE_PERIOD)
                    })
                    .unwrap_or(false);
                if recently_unsubscribed {
                    tracing::debug!(
                        message = %message_label(msg),
                        "WS message dropped for recently unsubscribed symbol"
                    );
                } else {
                    // Messages for unsubscribed coins are expected during shutdown.
                    // Always log at DEBUG to avoid spam - the grace period check
                    // above is for cleanup, not for deciding whether to warn.
                    tracing::debug!(message = %message_label(msg), "WS message for unsubscribed symbol dropped");
                }
            }
        }
    }
    false
}

/// Extract the coin/user symbol from a message, for unsubscribe-grace lookup.
fn message_symbol(msg: &HyperliquidWsInboundMessage) -> Option<String> {
    match msg {
        HyperliquidWsInboundMessage::L2Book(book) => Some(book.coin.clone()),
        HyperliquidWsInboundMessage::ActiveAssetCtx(ctx) => Some(ctx.coin.clone()),
        HyperliquidWsInboundMessage::Trades(trades) => {
            trades.first().map(|t| t.coin.clone())
        }
        HyperliquidWsInboundMessage::User(_)
        | HyperliquidWsInboundMessage::OrderUpdates(_)
        | HyperliquidWsInboundMessage::NonFundingLedger(_) => {
            // User messages don't carry a coin — they're identified by user address.
            // The unsubscribed_coins map stores user addresses too.
            None
        }
        _ => None,
    }
}

pub(crate) fn message_label(msg: &HyperliquidWsInboundMessage) -> String {
    match msg {
        HyperliquidWsInboundMessage::Pong => "pong".to_string(),
        HyperliquidWsInboundMessage::L2Book(book) => format!("l2Book:{}", book.coin),
        HyperliquidWsInboundMessage::ActiveAssetCtx(ctx) => format!("activeAssetCtx:{}", ctx.coin),
        HyperliquidWsInboundMessage::Trades(trades) => format!(
            "trades:{}",
            trades.first().map(|trade| trade.coin.as_str()).unwrap_or("<empty>")
        ),
        HyperliquidWsInboundMessage::User(_) => "user".to_string(),
        HyperliquidWsInboundMessage::OrderUpdates(_) => "orderUpdates".to_string(),
        HyperliquidWsInboundMessage::NonFundingLedger(_) => "userNonFundingLedgerUpdates".to_string(),
        HyperliquidWsInboundMessage::SubscriptionResponse(resp) => format!(
            "subscriptionResponse:{}",
            subscription_from_response(resp)
                .map(|sub| sub.label())
                .unwrap_or_else(|| "<unknown>".to_string())
        ),
        HyperliquidWsInboundMessage::Candle(data) => format!(
            "candle:{}:{}",
            data.get("s").and_then(|s| s.as_str()).unwrap_or("<unknown>"),
            data.get("i").and_then(|i| i.as_str()).unwrap_or("<unknown>")
        ),
        HyperliquidWsInboundMessage::Unknown { channel, .. } => format!("unknown:{channel}"),
    }
}

/// Venue subscribe rejection (2026-12-19 paper): after a WS reset,
/// replayed subscriptions hit HL's 1000-channel cap while the old
/// set is not yet reaped. Error frames carry no subscription id, so
/// the only sound recovery is whole-connection reconnect after a
/// reap delay. Warn-and-ignore = permanently dead coins.
pub(crate) fn is_subscribe_rejection(msg: &HyperliquidWsInboundMessage) -> bool {
    match msg {
        HyperliquidWsInboundMessage::Unknown { channel, data } => {
            channel == "error"
                && data.to_string().contains("Cannot subscribe to more than")
        }
        // A single invalid/delisted coin rejection must NOT tear
        // down the whole connection (permanent reconnect storm);
        // dispatch already errors that one subscriber.
        HyperliquidWsInboundMessage::SubscriptionResponse(_) => false,
        _ => false,
    }
}

/// Reconnect delay after subscribe rejections: give HL time to reap
/// the old subscription set before replaying (5s,10s,20s,cap 30s).
pub(crate) fn rejection_backoff(rejections: u32) -> Duration {
    let shift = rejections.min(3);
    Duration::from_secs(5u64 << shift).min(Duration::from_secs(30))
}

fn fanout_error(
    subscriptions: &HashMap<HyperliquidSubscription, ManagedSubscription>,
    error: String,
) {
    for managed in subscriptions.values() {
        let _ = managed.sender.send(Err(error.clone()));
    }
}

/// Marker sent to all subscribers when the manager tears the connection down
/// for a RECONNECT (transport reset / idle watchdog / stream end). Consumers
/// MUST treat this as "a reconnect is happening, subscriptions will be
/// replayed" — NOT a per-stream error; the manager logs the cause once at
/// warn and the loop replays all subscriptions on the fresh connection.
/// Mirrors the SHUTDOWN_MARKER pattern in core/src/orderbook/sync.rs.
pub const WS_RECONNECTING_MARKER: &str = "__ws_reconnecting__";

/// True when an error string is a transport-level reconnect marker rather
/// than a per-stream failure. Consumers use this to downgrade logging
/// (debug) vs genuine stream errors (warn).
pub fn is_reconnect_marker(e: &str) -> bool {
    e == WS_RECONNECTING_MARKER
        || e == "websocket connection closed"
        || e == "websocket stream ended"
        || e.starts_with("websocket idle watchdog")
        || e.starts_with("websocket heartbeat failed")
        || e == "WS recv error: websocket connection closed"
}

pub(crate) fn managed_stream<T, F>(
    manager: HyperliquidWsManager,
    subscription: HyperliquidSubscription,
    parse: F,
) -> impl futures_core::Stream<Item = Result<T, String>> + Send + 'static
where
    T: Send + 'static,
    F: Fn(HyperliquidWsInboundMessage) -> Vec<Result<T, String>> + Send + Sync + 'static,
{
    async_stream::stream! {
        let mut receiver = match manager.subscribe(subscription.clone()).await {
            Ok(receiver) => receiver,
            Err(err) => {
                yield Err(err);
                return;
            }
        };

        struct ReleaseOnDrop {
            manager: HyperliquidWsManager,
            subscription: HyperliquidSubscription,
        }

        impl Drop for ReleaseOnDrop {
            fn drop(&mut self) {
                self.manager.unsubscribe(self.subscription.clone());
            }
        }

        let _release_on_drop = ReleaseOnDrop { manager, subscription };

        loop {
            match receiver.recv().await {
                Ok(Ok(message)) => {
                    for item in parse(message) {
                        yield item;
                    }
                }
                Ok(Err(err)) => yield Err(err),
                Err(broadcast::error::RecvError::Closed) => {
                    // This is expected during shutdown when the WS manager closes
                    // all broadcast channels. Log at DEBUG level to avoid spam.
                    tracing::debug!(subscription = %_release_on_drop.subscription.label(), "managed stream receiver closed");
                    yield Err("websocket subscription closed".to_string());
                    return;
                }
                Err(broadcast::error::RecvError::Lagged(skipped)) => {
                    warn!(
                        subscription = %_release_on_drop.subscription.label(),
                        skipped = skipped,
                        "managed stream receiver lagged"
                    );
                    yield Err(format!("websocket subscription lagged by {skipped} messages"));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_cap_error_is_subscribe_rejection() {
        let msg = HyperliquidWsInboundMessage::Unknown {
            channel: "error".to_string(),
            data: serde_json::json!("Cannot subscribe to more than 1000 channels"),
        };
        assert!(is_subscribe_rejection(&msg));
    }

    #[test]
    fn other_unknown_frames_are_not_rejections() {
        for (channel, data) in [
            ("error", serde_json::json!("some other venue error")),
            ("candle", serde_json::json!("Cannot subscribe to more than 1000 channels")),
            ("error", serde_json::json!({"code": 1})),
        ] {
            let msg = HyperliquidWsInboundMessage::Unknown {
                channel: channel.to_string(),
                data,
            };
            assert!(!is_subscribe_rejection(&msg), "{channel}");
        }
    }

    #[test]
    fn failed_subscription_response_is_not_whole_socket_rejection() {
        let msg = HyperliquidWsInboundMessage::SubscriptionResponse(
            HyperliquidWsSubscriptionResponse {
                method: None,
                subscription: serde_json::json!({"type": "activeAssetCtx", "coin": "BTC"}),
                success: Some(false),
            },
        );
        assert!(!is_subscribe_rejection(&msg), "single-coin rejection must not reconnect whole socket");
        let ok = HyperliquidWsInboundMessage::SubscriptionResponse(
            HyperliquidWsSubscriptionResponse {
                method: None,
                subscription: serde_json::json!({"type": "activeAssetCtx", "coin": "BTC"}),
                success: Some(true),
            },
        );
        assert!(!is_subscribe_rejection(&ok));
    }

    #[test]
    fn rejection_backoff_waits_for_reap_then_caps() {
        assert_eq!(rejection_backoff(0), Duration::from_secs(5));
        assert_eq!(rejection_backoff(1), Duration::from_secs(10));
        assert_eq!(rejection_backoff(2), Duration::from_secs(20));
        assert_eq!(rejection_backoff(3), Duration::from_secs(30));
        assert_eq!(rejection_backoff(100), Duration::from_secs(30));
    }
}
