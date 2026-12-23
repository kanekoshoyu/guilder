// Code generated from abstraction/trading.yaml by abstraction/codegen. DO NOT EDIT.

// Package guilderabstraction is the Go form of the Guilder trading
// abstraction defined in abstraction/trading.yaml, the only source.
//
// Type mapping: Decimal is string (exact decimal text, never float),
// Option<T> is *T (nil means absent), Stream<T> is <-chan T, and a
// method returning Result<T, E> returns (T, error); streamed results
// arrive as Result[T] values on the channel.
package guilderabstraction

// Provenance of this generated package: the trading.yaml it was
// generated from. Verify TradingYamlSha256 when pinning a version.
const (
	TradingYamlVersion = "0.2.0"
	TradingYamlSha256  = "d6e216466faa4143898b0d8d03621f072a0f759612aa4fa3482286f7e7cd52eb"
)

// PerpLedgerToken: sentinel AccountBalance token encoding the futures (perp) ledger row; abstraction-owned, consumers never compare directly
const PerpLedgerToken string = "__PERP__"

// Result is one streamed outcome: Value on success, Err on failure.
type Result[T any] struct {
	Value T
	Err   error
}

type Status string

const (
	StatusSuccess    Status = "Success"
	StatusInProgress Status = "InProgress"
	StatusCompleted  Status = "Completed"
	StatusFailed     Status = "Failed"
)

// Side: orderbook side
type Side string

const (
	SideBid Side = "Bid"
	SideAsk Side = "Ask"
)

// OrderSide: direction of an order
type OrderSide string

const (
	OrderSideBuy  OrderSide = "Buy"
	OrderSideSell OrderSide = "Sell"
)

// OrderStatus: lifecycle state of an order
type OrderStatus string

const (
	OrderStatusPlaced          OrderStatus = "Placed"
	OrderStatusPartiallyFilled OrderStatus = "PartiallyFilled"
	OrderStatusFilled          OrderStatus = "Filled"
	OrderStatusCancelled       OrderStatus = "Cancelled"
	OrderStatusRejected        OrderStatus = "Rejected"
	OrderStatusExpired         OrderStatus = "Expired"
)

// MarketType: type of market
type MarketType string

const (
	MarketTypeSpot      MarketType = "Spot"
	MarketTypeFuture    MarketType = "Future"
	MarketTypePerpetual MarketType = "Perpetual"
)

// OrderType: order execution type
type OrderType string

const (
	OrderTypeMarket     OrderType = "Market"
	OrderTypeLimit      OrderType = "Limit"
	OrderTypeTakeProfit OrderType = "TakeProfit"
	OrderTypeStopLoss   OrderType = "StopLoss"
)

// TimeInForce: how long an order remains active
type TimeInForce string

const (
	TimeInForceGtc TimeInForce = "Gtc"
	TimeInForceIoc TimeInForce = "Ioc"
	TimeInForceFok TimeInForce = "Fok"
	TimeInForceAlo TimeInForce = "Alo"
)

// VolumeDenomination: which currency the volume is expressed in
type VolumeDenomination string

const (
	VolumeDenominationBase  VolumeDenomination = "Base"
	VolumeDenominationQuote VolumeDenomination = "Quote"
)

// AssetClass: broad class of asset
type AssetClass string

const (
	AssetClassCrypto     AssetClass = "Crypto"
	AssetClassStablecoin AssetClass = "Stablecoin"
	AssetClassFiat       AssetClass = "Fiat"
)

// StreamErrorKind: typed stream error kind (ABS-2)
type StreamErrorKind string

const (
	StreamErrorKindReconnecting StreamErrorKind = "Reconnecting"
	StreamErrorKindGap          StreamErrorKind = "Gap"
	StreamErrorKindAuthDead     StreamErrorKind = "AuthDead"
	StreamErrorKindStale        StreamErrorKind = "Stale"
	StreamErrorKindTerminal     StreamErrorKind = "Terminal"
	StreamErrorKindUnsupported  StreamErrorKind = "Unsupported"
)

// BackpressurePolicy: coalescible may drop-oldest counted, lossless never silent (ABS-2)
type BackpressurePolicy string

const (
	BackpressurePolicyCoalescible BackpressurePolicy = "Coalescible"
	BackpressurePolicyLossless    BackpressurePolicy = "Lossless"
)

type ResyncReason string

const (
	ResyncReasonGap           ResyncReason = "Gap"
	ResyncReasonReconnect     ResyncReason = "Reconnect"
	ResyncReasonStale         ResyncReason = "Stale"
	ResyncReasonSnapshotFirst ResyncReason = "SnapshotFirst"
)

// Environment: venue environment; the mode IS the environment (one-network rule)
type Environment string

const (
	EnvironmentMainnet Environment = "Mainnet"
	EnvironmentTestnet Environment = "Testnet"
)

// LedgerKind: which ledger a balance row belongs to; tradable margin is Perp only
type LedgerKind string

const (
	LedgerKindSpot LedgerKind = "Spot"
	LedgerKindPerp LedgerKind = "Perp"
)

// ExchangeErrorKind discriminates ExchangeError variants.
type ExchangeErrorKind string

const (
	ExchangeErrorKindRateLimited  ExchangeErrorKind = "RateLimited"
	ExchangeErrorKindReconnecting ExchangeErrorKind = "Reconnecting"
	ExchangeErrorKindRejected     ExchangeErrorKind = "Rejected"
	ExchangeErrorKindUnknownOrder ExchangeErrorKind = "UnknownOrder"
	ExchangeErrorKindAuth         ExchangeErrorKind = "Auth"
	ExchangeErrorKindTransport    ExchangeErrorKind = "Transport"
	ExchangeErrorKindOther        ExchangeErrorKind = "Other"
)

// ExchangeError: typed venue error taxonomy; classification of venue strings lives in the venue adapter
type ExchangeError struct {
	Kind         ExchangeErrorKind `json:"kind"`
	RetryAfterMs *uint64           `json:"retry_after_ms,omitempty"`
	Message      string            `json:"message"`
}

// Error implements the error interface for ExchangeError.
func (e ExchangeError) Error() string {
	if e.Message != "" {
		return string(e.Kind) + ": " + e.Message
	}
	return string(e.Kind)
}

// PositionSide: side of a sampled liquidation position
type PositionSide string

const (
	PositionSideLong  PositionSide = "Long"
	PositionSideShort PositionSide = "Short"
)

// Flow: direction price must move to reach the liquidation price
type Flow string

const (
	FlowUp   Flow = "Up"
	FlowDown Flow = "Down"
)

// ListingEvent: one lifecycle event for one symbol on one venue
type ListingEvent struct {
	Ticker    string `json:"ticker"`
	Exchange  string `json:"exchange"`
	Event     string `json:"event"`
	EventTime string `json:"event_time"`
}

// SymbolStatus: current tradeable status of one symbol
type SymbolStatus struct {
	Ticker     string `json:"ticker"`
	Exchange   string `json:"exchange"`
	IsDelisted bool   `json:"is_delisted"`
}

// L2Update: single L2 orderbook price level update
type L2Update struct {
	Symbol   string `json:"symbol"`
	Price    string `json:"price"`
	Volume   string `json:"volume"`
	Side     Side   `json:"side"`
	Sequence int64  `json:"sequence"`
}

// L2Level: single price level within an L2 snapshot
type L2Level struct {
	Price  string `json:"price"`
	Volume string `json:"volume"`
}

// L2Snapshot: full L2 orderbook snapshot
type L2Snapshot struct {
	Symbol   string    `json:"symbol"`
	Bids     []L2Level `json:"bids"`
	Asks     []L2Level `json:"asks"`
	Sequence int64     `json:"sequence"`
}

// Liquidation: forced liquidation event
type Liquidation struct {
	Symbol           string    `json:"symbol"`
	Side             OrderSide `json:"side"`
	LiquidatedUser   string    `json:"liquidated_user"`
	NotionalPosition string    `json:"notional_position"`
	AccountValue     string    `json:"account_value"`
}

// AssetContext: snapshot of market metrics
type AssetContext struct {
	Symbol       string  `json:"symbol"`
	OpenInterest string  `json:"open_interest"`
	FundingRate  string  `json:"funding_rate"`
	MarkPrice    string  `json:"mark_price"`
	DayVolume    string  `json:"day_volume"`
	MidPrice     *string `json:"mid_price,omitempty"`
	OraclePrice  *string `json:"oracle_price,omitempty"`
	Premium      *string `json:"premium,omitempty"`
	PrevDayPrice *string `json:"prev_day_price,omitempty"`
	SzDecimals   int32   `json:"sz_decimals"`
}

// PredictedFunding: predicted funding rate for a symbol at a venue
type PredictedFunding struct {
	Symbol            string `json:"symbol"`
	Venue             string `json:"venue"`
	FundingRate       string `json:"funding_rate"`
	NextFundingTimeMs int64  `json:"next_funding_time_ms"`
}

// Fill: market trade event
type Fill struct {
	Symbol      string    `json:"symbol"`
	Price       string    `json:"price"`
	Volume      string    `json:"volume"`
	Side        OrderSide `json:"side"`
	TimestampMs int64     `json:"timestamp_ms"`
	TradeID     int64     `json:"trade_id"`
}

// Position: open trading position
type Position struct {
	Symbol     string    `json:"symbol"`
	Side       OrderSide `json:"side"`
	Size       string    `json:"size"`
	EntryPrice string    `json:"entry_price"`
}

// OpenOrder: resting order
type OpenOrder struct {
	OrderID        int64      `json:"order_id"`
	Symbol         string     `json:"symbol"`
	Side           OrderSide  `json:"side"`
	Price          string     `json:"price"`
	Quantity       string     `json:"quantity"`
	FilledQuantity string     `json:"filled_quantity"`
	OrderType      *OrderType `json:"order_type,omitempty"`
	TriggerPrice   *string    `json:"trigger_price,omitempty"`
	ReduceOnly     bool       `json:"reduce_only"`
}

// OrderPlacement: order placement response
type OrderPlacement struct {
	OrderID      int64     `json:"order_id"`
	Symbol       string    `json:"symbol"`
	Side         OrderSide `json:"side"`
	Price        string    `json:"price"`
	Quantity     string    `json:"quantity"`
	TimestampMs  int64     `json:"timestamp_ms"`
	Cloid        *string   `json:"cloid,omitempty"`
	OrderType    OrderType `json:"order_type"`
	TriggerPrice *string   `json:"trigger_price,omitempty"`
	ReduceOnly   bool      `json:"reduce_only"`
}

// UserFill: execution of the user's own order
type UserFill struct {
	OrderID     int64     `json:"order_id"`
	Symbol      string    `json:"symbol"`
	Side        OrderSide `json:"side"`
	Price       string    `json:"price"`
	Quantity    string    `json:"quantity"`
	FeeUsd      string    `json:"fee_usd"`
	TimestampMs int64     `json:"timestamp_ms"`
	Cloid       *string   `json:"cloid,omitempty"`
}

// OrderUpdate: order lifecycle update
type OrderUpdate struct {
	OrderID           int64       `json:"order_id"`
	Symbol            string      `json:"symbol"`
	Status            OrderStatus `json:"status"`
	Side              *OrderSide  `json:"side,omitempty"`
	Price             *string     `json:"price,omitempty"`
	Quantity          *string     `json:"quantity,omitempty"`
	RemainingQuantity *string     `json:"remaining_quantity,omitempty"`
	TimestampMs       int64       `json:"timestamp_ms"`
	Cloid             *string     `json:"cloid,omitempty"`
}

// FundingPayment: funding payment applied to a position
type FundingPayment struct {
	Symbol      string `json:"symbol"`
	AmountUsd   string `json:"amount_usd"`
	TimestampMs int64  `json:"timestamp_ms"`
}

// Deposit: deposit event
type Deposit struct {
	Asset       string `json:"asset"`
	AmountUsd   string `json:"amount_usd"`
	TimestampMs int64  `json:"timestamp_ms"`
}

// Withdrawal: withdrawal event
type Withdrawal struct {
	Asset       string `json:"asset"`
	AmountUsd   string `json:"amount_usd"`
	TimestampMs int64  `json:"timestamp_ms"`
}

// AccountBalance: per-asset balance from spotClearinghouseState with margin health
type AccountBalance struct {
	Token       string  `json:"token"`
	Equity      string  `json:"equity"`
	Free        string  `json:"free"`
	Safe        *string `json:"safe,omitempty"`
	Usable      string  `json:"usable"`
	Hold        string  `json:"hold"`
	MarginUsed  *string `json:"margin_used,omitempty"`
	Maintenance *string `json:"maintenance,omitempty"`
	SettledUsd  *string `json:"settled_usd,omitempty"`
}

// UserRateLimit: user's address-level API rate limit budget from Hyperliquid's userRateLimit endpoint
type UserRateLimit struct {
	CumulativeVolume string `json:"cumulative_volume"`
	RequestsUsed     int64  `json:"requests_used"`
	RequestsCap      int64  `json:"requests_cap"`
	RequestsSurplus  int64  `json:"requests_surplus"`
}

// LedgerBalance: one typed ledger row (venue-neutral form of AccountBalance)
type LedgerBalance struct {
	Kind        LedgerKind `json:"kind"`
	Asset       string     `json:"asset"`
	Equity      string     `json:"equity"`
	Free        string     `json:"free"`
	Safe        *string    `json:"safe,omitempty"`
	Usable      string     `json:"usable"`
	Hold        string     `json:"hold"`
	MarginUsed  *string    `json:"margin_used,omitempty"`
	Maintenance *string    `json:"maintenance,omitempty"`
	SettledUsd  *string    `json:"settled_usd,omitempty"`
}

// AccountSnapshot: typed account snapshot with as-of timestamp and monotonic generation
type AccountSnapshot struct {
	Ledgers    []LedgerBalance `json:"ledgers"`
	Positions  []Position      `json:"positions"`
	OpenOrders []OpenOrder     `json:"open_orders"`
	AsOfMs     int64           `json:"as_of_ms"`
	Generation uint64          `json:"generation"`
}

// BudgetSnapshot: REST/address budget water level; sampling does not consume budget
type BudgetSnapshot struct {
	RestRemaining    uint32  `json:"rest_remaining"`
	RestMax          uint32  `json:"rest_max"`
	WindowEntries    uint64  `json:"window_entries"`
	AddressRemaining *uint64 `json:"address_remaining,omitempty"`
}

// AgentApproval: agent/API-wallet approval verification result
type AgentApproval struct {
	AccountID    string  `json:"account_id"`
	AgentID      string  `json:"agent_id"`
	ValidUntilMs *uint64 `json:"valid_until_ms,omitempty"`
	ListedAgents uint64  `json:"listed_agents"`
}

// ClientOrderId: client order id: 0x + 32 hex chars (128-bit), opaque to trader code
type ClientOrderId struct {
	Value string `json:"value"`
}

// InstrumentRules: instrument precision rules as data; venue contract differences override Exchange::instrument_rules
type InstrumentRules struct {
	SzDecimals uint8 `json:"sz_decimals"`
}

// ExchangeHandle: one shared exchange handle; cloning shares the same venue client (one nonce tracker, one budget)
type ExchangeHandle struct {
	Value Exchange `json:"value"`
}

// LiqPosition: one sampled position, venue-neutral; notional absolute quote value, liq_price None retained as null notional
type LiqPosition struct {
	AccountID string       `json:"account_id"`
	Symbol    string       `json:"symbol"`
	Side      PositionSide `json:"side"`
	Notional  string       `json:"notional"`
	LiqPrice  *string      `json:"liq_price,omitempty"`
}

// MarkInfo: mark price plus total open-interest notional (coverage base)
type MarkInfo struct {
	Mark       string `json:"mark"`
	OINotional string `json:"oi_notional"`
}

// LiquidationMap: liquidation map data product like the order book; buckets keyed by non-negative index per Flow, compute in guilder-core
type LiquidationMap struct {
	Symbol       string           `json:"symbol"`
	Mark         string           `json:"mark"`
	OINotional   string           `json:"oi_notional"`
	SampledLong  string           `json:"sampled_long"`
	SampledShort string           `json:"sampled_short"`
	NullLong     string           `json:"null_long"`
	NullShort    string           `json:"null_short"`
	NPositions   uint64           `json:"n_positions"`
	BucketBp     int64            `json:"bucket_bp"`
	BucketsUp    map[int64]string `json:"buckets_up"`
	BucketsDown  map[int64]string `json:"buckets_down"`
	Top1Share    string           `json:"top1_share"`
	Top10Share   string           `json:"top10_share"`
}

// EcdsaSignature: ECDSA recoverable signature (secp256k1) returned by external signers
type EcdsaSignature struct {
	R [32]byte `json:"r"`
	S [32]byte `json:"s"`
	V uint8    `json:"v"`
}

// StreamError: ABS type StreamError
type StreamError struct {
	Kind         StreamErrorKind `json:"kind"`
	Message      string          `json:"message"`
	RetryAfterMs *int64          `json:"retry_after_ms,omitempty"`
}

// SubscriptionAck: ABS type SubscriptionAck
type SubscriptionAck struct {
	SubscriptionID string `json:"subscription_id"`
	Stream         string `json:"stream"`
	Generation     int64  `json:"generation"`
	StaleAfterMs   int64  `json:"stale_after_ms"`
}

// StreamHeartbeat: ABS type StreamHeartbeat
type StreamHeartbeat struct {
	Stream       string `json:"stream"`
	ExchangeTsMs int64  `json:"exchange_ts_ms"`
	ReceiveTsMs  int64  `json:"receive_ts_ms"`
	Sequence     int64  `json:"sequence"`
}

// Candle: ABS type Candle
type Candle struct {
	Symbol       string `json:"symbol"`
	IntervalMs   int64  `json:"interval_ms"`
	OpenTsMs     int64  `json:"open_ts_ms"`
	CloseTsMs    int64  `json:"close_ts_ms"`
	ExchangeTsMs int64  `json:"exchange_ts_ms"`
	ReceiveTsMs  int64  `json:"receive_ts_ms"`
	Open         string `json:"open"`
	High         string `json:"high"`
	Low          string `json:"low"`
	Close        string `json:"close"`
	Volume       string `json:"volume"`
	Closed       bool   `json:"closed"`
	Sequence     int64  `json:"sequence"`
}

// MissingRange: ABS type MissingRange
type MissingRange struct {
	FromTsMs int64 `json:"from_ts_ms"`
	ToTsMs   int64 `json:"to_ts_ms"`
}

// WarmupValidity: ABS type WarmupValidity
type WarmupValidity struct {
	Complete      bool           `json:"complete"`
	Percent       string         `json:"percent"`
	MissingCount  int64          `json:"missing_count"`
	MissingRanges []MissingRange `json:"missing_ranges"`
	RequestID     string         `json:"request_id"`
}

// Provenance: ABS type Provenance
type Provenance struct {
	SpecVersion        string `json:"spec_version"`
	SpecSha256         string `json:"spec_sha256"`
	ConverterVersion   string `json:"converter_version"`
	TradingYamlVersion string `json:"trading_yaml_version"`
	TradingYamlSha256  string `json:"trading_yaml_sha256"`
}

// TestServer: test server network connection
type TestServer interface {
	// Ping: test ping
	Ping() (bool, error)
	// GetServerTime: get server local time
	GetServerTime() (int64, error)
}

// GetMarketData: get market data such as symbol, price and volume
type GetMarketData interface {
	// GetSymbol: get symbol, such as BTCUSD
	GetSymbol() ([]string, error)
	// GetPrice: get mid-price of a symbol (e.g. BTCUSD -> 67000.0)
	GetPrice(symbol string) (string, error)
	// GetOpenInterest: get current open interest for a symbol
	GetOpenInterest(symbol string) (string, error)
	// GetAssetContext: get snapshot of market metrics (OI, funding rate, mark price, 24h volume)
	GetAssetContext(symbol string) (AssetContext, error)
	// GetAllAssetContexts: get all asset context snapshots in one call (prefer over repeated get_asset_context)
	GetAllAssetContexts() ([]AssetContext, error)
	// GetSzDecimals: get the number of decimal places for order size for a symbol (static metadata)
	GetSzDecimals(symbol string) (int32, error)
	// GetAllSzDecimals: get sz_decimals for all symbols in one call (prefer over repeated get_sz_decimals)
	GetAllSzDecimals() (map[string]int32, error)
	// GetPredictedFundings: get predicted funding rates for all symbols across all venues
	GetPredictedFundings() ([]PredictedFunding, error)
	// GetL2Orderbook: get full L2 orderbook snapshot for a symbol (for initialization)
	GetL2Orderbook(symbol string) (L2Snapshot, error)
}

// ManageOrder: place, change, cancel order
type ManageOrder interface {
	// PlaceOrder: place order with optional client order ID for end-to-end tracking
	PlaceOrder(symbol string, side OrderSide, price string, volume string, orderType OrderType, timeInForce TimeInForce, triggerPrice *string, reduceOnly bool, cloid *string) (OrderPlacement, error)
	// ChangeOrderByCloid: change order
	ChangeOrderByCloid(cloid int64, price string, volume string) (int64, error)
	// CancelOrderByCloid: cancel order by cloid
	CancelOrderByCloid(cloid string) error
	// CancelAllOrder: cancel all order regardless of cloid/symbol
	CancelAllOrder() (bool, error)
}

// SubscribeMarketData: subscribe to streaming market data
type SubscribeMarketData interface {
	// SubscribeL2Update: subscribe to L2 orderbook updates for a symbol
	SubscribeL2Update(symbol string) <-chan Result[L2Update]
	// SubscribeL2Snapshot: subscribe to full L2 orderbook snapshots for a symbol
	SubscribeL2Snapshot(symbol string) <-chan Result[L2Snapshot]
	// SubscribeFill: subscribe to market fill events for a symbol
	SubscribeFill(symbol string) <-chan Result[Fill]
	// SubscribeAssetContext: subscribe to asset context updates (OI, funding rate, mark price, 24h volume)
	SubscribeAssetContext(symbol string) <-chan Result[AssetContext]
	// SubscribeLiquidation: subscribe to liquidation events for a user address
	SubscribeLiquidation(user string) <-chan Result[Liquidation]
	// UnsubscribeAll: unsubscribe from all market data streams (graceful shutdown)
	UnsubscribeAll()
}

// GetAccountSnapshot: query authenticated account snapshot
type GetAccountSnapshot interface {
	// GetPositions: get current open positions
	GetPositions() ([]Position, error)
	// GetOpenOrders: get currently resting orders
	GetOpenOrders() ([]OpenOrder, error)
	// GetBalance: get all per-asset account balances with margin health
	GetBalance() ([]AccountBalance, error)
	// GetUserRateLimit: get user's address-level API rate limit budget (remaining requests, cumulative volume, cap)
	GetUserRateLimit() (UserRateLimit, error)
}

// SubscribeUserEvents: subscribe to authenticated user account events
type SubscribeUserEvents interface {
	// SubscribeUserFills: stream executions of the user's own orders
	SubscribeUserFills() <-chan Result[UserFill]
	// SubscribeOrderUpdates: stream order lifecycle updates
	SubscribeOrderUpdates() <-chan Result[OrderUpdate]
	// SubscribeFundingPayments: stream funding payments applied to positions
	SubscribeFundingPayments() <-chan Result[FundingPayment]
	// SubscribeDeposits: stream account deposit events
	SubscribeDeposits() <-chan Result[Deposit]
	// SubscribeWithdrawals: stream account withdrawal events
	SubscribeWithdrawals() <-chan Result[Withdrawal]
	// SubscribeSpotBalance: subscribe to spot wallet balance updates for the registered user address (requires authentication)
	SubscribeSpotBalance() <-chan Result[[]AccountBalance]
	// SubscribeSpotBalanceWithAddress: subscribe to spot wallet balance updates for a specific address
	SubscribeSpotBalanceWithAddress(address string) <-chan Result[[]AccountBalance]
	// UnsubscribeUserEvents: unsubscribe from all user event streams
	UnsubscribeUserEvents()
}

// SubscribeMarketDataOps: operational helpers for market data subscriptions (unsubscribe)
type SubscribeMarketDataOps interface {
	// UnsubscribeMarketData: unsubscribe from market data streams for a symbol
	UnsubscribeMarketData(symbol string)
}

// ListingEventSource: authoritative token lifecycle events (list/delist) straight from the exchange
type ListingEventSource interface {
	// GetListingEvents: full listing/delist event stream; exchange is the single source of truth
	GetListingEvents() ([]ListingEvent, error)
	// GetCurrentUniverse: tickers tradeable right now (with delist flag where the venue exposes it)
	GetCurrentUniverse() ([]SymbolStatus, error)
}

// SubscribeCandles: candle stream, ack first then snapshot-first stream (ABS-3)
type SubscribeCandles interface {
	// SubscribeCandles: subscribe ack, ready when Ok
	SubscribeCandles(symbol string, intervalMs int64) (SubscriptionAck, error)
	// SubscribeCandleStream: closed/open candle stream, typed errors
	SubscribeCandleStream(symbol string, intervalMs int64) <-chan Result[Candle]
}

// WarmupSource: validity completeness, timestamp presence only (ABS-4)
type WarmupSource interface {
	Validity(requestID string, dataType string, coins []string, fromTsMs int64, toTsMs int64) (WarmupValidity, error)
}

// Exchange: typed account/order contract every venue implements; market data is NOT part (indexer single-source)
type Exchange interface {
	ManageOrder
	GetAccountSnapshot
	SubscribeUserEvents
	TestServer
	// VenueID: venue id as data
	VenueID() string
	Environment() Environment
	AccountID() *string
	AccountSnapshot() (AccountSnapshot, error)
	BudgetSnapshot() BudgetSnapshot
	// VerifyAgentApproval: fail-closed agent approval verification
	VerifyAgentApproval(agentID string) (AgentApproval, error)
	NewClientOrderID() ClientOrderId
	InstrumentRules(szDecimals uint8) InstrumentRules
}

// MarketDataVenue: combined market-data venue (ABS-6)
type MarketDataVenue interface {
	GetMarketData
	SubscribeMarketData
	SubscribeCandles
	ListingEventSource
	VenueID() string
}

// LiquidationMapSource: source serving the current liquidation map per symbol; None = no map built yet
type LiquidationMapSource interface {
	LiquidationMap(symbol string) *LiquidationMap
}

// LiquidationPositionSource: source of sampled positions feeding liquidation-map builds
type LiquidationPositionSource interface {
	LiquidationPositions(symbol string) []LiqPosition
}

// ExternalSigner: external signer trait for hardware-backed or custom signing backends
type ExternalSigner interface {
	// SignPrehash: sign a 32-byte pre-computed hash
	SignPrehash(digest [32]byte) (EcdsaSignature, error)
	SignerAddress() string
}
