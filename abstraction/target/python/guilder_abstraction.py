from abc import ABC, abstractmethod
from enum import Enum
from typing import Iterator, AsyncIterator

PERP_LEDGER_TOKEN = "__PERP__"

class Status(Enum):
	Success = 1
	InProgress = 2
	Completed = 3
	Failed = 4

class Side(Enum):
	"""orderbook side"""
	Bid = 1
	Ask = 2

class OrderSide(Enum):
	"""direction of an order"""
	Buy = 1
	Sell = 2

class OrderStatus(Enum):
	"""lifecycle state of an order"""
	Placed = 1
	PartiallyFilled = 2
	Filled = 3
	Cancelled = 4
	Rejected = 5
	Expired = 6

class MarketType(Enum):
	"""type of market"""
	Spot = 1
	Future = 2
	Perpetual = 3

class OrderType(Enum):
	"""order execution type"""
	Market = 1
	Limit = 2
	TakeProfit = 3
	StopLoss = 4

class TimeInForce(Enum):
	"""how long an order remains active"""
	Gtc = 1
	Ioc = 2
	Fok = 3
	Alo = 4

class VolumeDenomination(Enum):
	"""which currency the volume is expressed in"""
	Base = 1
	Quote = 2

class AssetClass(Enum):
	"""broad class of asset"""
	Crypto = 1
	Stablecoin = 2
	Fiat = 3

class StreamErrorKind(Enum):
	"""typed stream error kind (ABS-2)"""
	Reconnecting = 1
	Gap = 2
	AuthDead = 3
	Stale = 4
	Terminal = 5
	Unsupported = 6

class BackpressurePolicy(Enum):
	"""coalescible may drop-oldest counted, lossless never silent (ABS-2)"""
	Coalescible = 1
	Lossless = 2

class ResyncReason(Enum):
	Gap = 1
	Reconnect = 2
	Stale = 3
	SnapshotFirst = 4

class Environment(Enum):
	"""venue environment; the mode IS the environment (one-network rule)"""
	Mainnet = 1
	Testnet = 2

class LedgerKind(Enum):
	"""which ledger a balance row belongs to; tradable margin is Perp only"""
	Spot = 1
	Perp = 2

class ExchangeError(Enum):
	"""typed venue error taxonomy; classification of venue strings lives in the venue adapter"""
	RateLimited = 1
	Reconnecting = 2
	Rejected = 3
	UnknownOrder = 4
	Auth = 5
	Transport = 6
	Other = 7

class PositionSide(Enum):
	"""side of a sampled liquidation position"""
	Long = 1
	Short = 2

class Flow(Enum):
	"""direction price must move to reach the liquidation price"""
	Up = 1
	Down = 2

class ListingEvent:
	"""one lifecycle event for one symbol on one venue"""
	def __init__(self, ticker: str, exchange: str, event: str, event_time: str):
		self.ticker = ticker
		self.exchange = exchange
		self.event = event
		self.event_time = event_time

class SymbolStatus:
	"""current tradeable status of one symbol"""
	def __init__(self, ticker: str, exchange: str, is_delisted: bool):
		self.ticker = ticker
		self.exchange = exchange
		self.is_delisted = is_delisted

class L2Update:
	"""single L2 orderbook price level update"""
	def __init__(self, symbol: str, price: str, volume: str, side: Side, sequence: int):
		self.symbol = symbol
		self.price = price
		self.volume = volume
		self.side = side
		self.sequence = sequence

class L2Level:
	"""single price level within an L2 snapshot"""
	def __init__(self, price: str, volume: str):
		self.price = price
		self.volume = volume

class L2Snapshot:
	"""full L2 orderbook snapshot"""
	def __init__(self, symbol: str, bids: list[L2Level], asks: list[L2Level], sequence: int):
		self.symbol = symbol
		self.bids = bids
		self.asks = asks
		self.sequence = sequence

class Liquidation:
	"""forced liquidation event"""
	def __init__(self, symbol: str, side: OrderSide, liquidated_user: str, notional_position: str, account_value: str):
		self.symbol = symbol
		self.side = side
		self.liquidated_user = liquidated_user
		self.notional_position = notional_position
		self.account_value = account_value

class AssetContext:
	"""snapshot of market metrics"""
	def __init__(self, symbol: str, open_interest: str, funding_rate: str, mark_price: str, day_volume: str, mid_price: Decimal | None, oracle_price: Decimal | None, premium: Decimal | None, prev_day_price: Decimal | None, sz_decimals: int):
		self.symbol = symbol
		self.open_interest = open_interest
		self.funding_rate = funding_rate
		self.mark_price = mark_price
		self.day_volume = day_volume
		self.mid_price = mid_price
		self.oracle_price = oracle_price
		self.premium = premium
		self.prev_day_price = prev_day_price
		self.sz_decimals = sz_decimals

class PredictedFunding:
	"""predicted funding rate for a symbol at a venue"""
	def __init__(self, symbol: str, venue: str, funding_rate: str, next_funding_time_ms: int):
		self.symbol = symbol
		self.venue = venue
		self.funding_rate = funding_rate
		self.next_funding_time_ms = next_funding_time_ms

class Fill:
	"""market trade event"""
	def __init__(self, symbol: str, price: str, volume: str, side: OrderSide, timestamp_ms: int, trade_id: int):
		self.symbol = symbol
		self.price = price
		self.volume = volume
		self.side = side
		self.timestamp_ms = timestamp_ms
		self.trade_id = trade_id

class Position:
	"""open trading position"""
	def __init__(self, symbol: str, side: OrderSide, size: str, entry_price: str):
		self.symbol = symbol
		self.side = side
		self.size = size
		self.entry_price = entry_price

class OpenOrder:
	"""resting order"""
	def __init__(self, order_id: int, symbol: str, side: OrderSide, price: str, quantity: str, filled_quantity: str, order_type: OrderType | None, trigger_price: Decimal | None, reduce_only: bool):
		self.order_id = order_id
		self.symbol = symbol
		self.side = side
		self.price = price
		self.quantity = quantity
		self.filled_quantity = filled_quantity
		self.order_type = order_type
		self.trigger_price = trigger_price
		self.reduce_only = reduce_only

class OrderPlacement:
	"""order placement response"""
	def __init__(self, order_id: int, symbol: str, side: OrderSide, price: str, quantity: str, timestamp_ms: int, cloid: String | None, order_type: OrderType, trigger_price: Decimal | None, reduce_only: bool):
		self.order_id = order_id
		self.symbol = symbol
		self.side = side
		self.price = price
		self.quantity = quantity
		self.timestamp_ms = timestamp_ms
		self.cloid = cloid
		self.order_type = order_type
		self.trigger_price = trigger_price
		self.reduce_only = reduce_only

class UserFill:
	"""execution of the user's own order"""
	def __init__(self, order_id: int, symbol: str, side: OrderSide, price: str, quantity: str, fee_usd: str, timestamp_ms: int, cloid: String | None):
		self.order_id = order_id
		self.symbol = symbol
		self.side = side
		self.price = price
		self.quantity = quantity
		self.fee_usd = fee_usd
		self.timestamp_ms = timestamp_ms
		self.cloid = cloid

class OrderUpdate:
	"""order lifecycle update"""
	def __init__(self, order_id: int, symbol: str, status: OrderStatus, side: OrderSide | None, price: Decimal | None, quantity: Decimal | None, remaining_quantity: Decimal | None, timestamp_ms: int, cloid: String | None):
		self.order_id = order_id
		self.symbol = symbol
		self.status = status
		self.side = side
		self.price = price
		self.quantity = quantity
		self.remaining_quantity = remaining_quantity
		self.timestamp_ms = timestamp_ms
		self.cloid = cloid

class FundingPayment:
	"""funding payment applied to a position"""
	def __init__(self, symbol: str, amount_usd: str, timestamp_ms: int):
		self.symbol = symbol
		self.amount_usd = amount_usd
		self.timestamp_ms = timestamp_ms

class Deposit:
	"""deposit event"""
	def __init__(self, asset: str, amount_usd: str, timestamp_ms: int):
		self.asset = asset
		self.amount_usd = amount_usd
		self.timestamp_ms = timestamp_ms

class Withdrawal:
	"""withdrawal event"""
	def __init__(self, asset: str, amount_usd: str, timestamp_ms: int):
		self.asset = asset
		self.amount_usd = amount_usd
		self.timestamp_ms = timestamp_ms

class AccountBalance:
	"""per-asset balance from spotClearinghouseState with margin health"""
	def __init__(self, token: str, equity: str, free: str, safe: Decimal | None, usable: str, hold: str, margin_used: Decimal | None, maintenance: Decimal | None, settled_usd: Decimal | None):
		self.token = token
		self.equity = equity
		self.free = free
		self.safe = safe
		self.usable = usable
		self.hold = hold
		self.margin_used = margin_used
		self.maintenance = maintenance
		self.settled_usd = settled_usd

class UserRateLimit:
	"""user's address-level API rate limit budget from Hyperliquid's userRateLimit endpoint"""
	def __init__(self, cumulative_volume: str, requests_used: int, requests_cap: int, requests_surplus: int):
		self.cumulative_volume = cumulative_volume
		self.requests_used = requests_used
		self.requests_cap = requests_cap
		self.requests_surplus = requests_surplus

class LedgerBalance:
	"""one typed ledger row (venue-neutral form of AccountBalance)"""
	def __init__(self, kind: LedgerKind, asset: str, equity: str, free: str, safe: Decimal | None, usable: str, hold: str, margin_used: Decimal | None, maintenance: Decimal | None, settled_usd: Decimal | None):
		self.kind = kind
		self.asset = asset
		self.equity = equity
		self.free = free
		self.safe = safe
		self.usable = usable
		self.hold = hold
		self.margin_used = margin_used
		self.maintenance = maintenance
		self.settled_usd = settled_usd

class AccountSnapshot:
	"""typed account snapshot with as-of timestamp and monotonic generation"""
	def __init__(self, ledgers: list[LedgerBalance], positions: list[Position], open_orders: list[OpenOrder], as_of_ms: int, generation: int):
		self.ledgers = ledgers
		self.positions = positions
		self.open_orders = open_orders
		self.as_of_ms = as_of_ms
		self.generation = generation

class BudgetSnapshot:
	"""REST/address budget water level; sampling does not consume budget"""
	def __init__(self, rest_remaining: int, rest_max: int, window_entries: int, address_remaining: u64 | None):
		self.rest_remaining = rest_remaining
		self.rest_max = rest_max
		self.window_entries = window_entries
		self.address_remaining = address_remaining

class AgentApproval:
	"""agent/API-wallet approval verification result"""
	def __init__(self, account_id: str, agent_id: str, valid_until_ms: u64 | None, listed_agents: int):
		self.account_id = account_id
		self.agent_id = agent_id
		self.valid_until_ms = valid_until_ms
		self.listed_agents = listed_agents

class ClientOrderId:
	"""client order id: 0x + 32 hex chars (128-bit), opaque to trader code"""
	def __init__(self, value):
		self.value = value

class InstrumentRules:
	"""instrument precision rules as data; venue contract differences override Exchange::instrument_rules"""
	def __init__(self, sz_decimals: int):
		self.sz_decimals = sz_decimals

class ExchangeHandle:
	"""one shared exchange handle; cloning shares the same venue client (one nonce tracker, one budget)"""
	def __init__(self, value):
		self.value = value

class LiqPosition:
	"""one sampled position, venue-neutral; notional absolute quote value, liq_price None retained as null notional"""
	def __init__(self, account_id: str, symbol: str, side: PositionSide, notional: str, liq_price: Decimal | None):
		self.account_id = account_id
		self.symbol = symbol
		self.side = side
		self.notional = notional
		self.liq_price = liq_price

class MarkInfo:
	"""mark price plus total open-interest notional (coverage base)"""
	def __init__(self, mark: str, oi_notional: str):
		self.mark = mark
		self.oi_notional = oi_notional

class LiquidationMap:
	"""liquidation map data product like the order book; buckets keyed by non-negative index per Flow, compute in guilder-core"""
	def __init__(self, symbol: str, mark: str, oi_notional: str, sampled_long: str, sampled_short: str, null_long: str, null_short: str, n_positions: int, bucket_bp: int, buckets_up: dict[i64, Decimal], buckets_down: dict[i64, Decimal], top1_share: str, top10_share: str):
		self.symbol = symbol
		self.mark = mark
		self.oi_notional = oi_notional
		self.sampled_long = sampled_long
		self.sampled_short = sampled_short
		self.null_long = null_long
		self.null_short = null_short
		self.n_positions = n_positions
		self.bucket_bp = bucket_bp
		self.buckets_up = buckets_up
		self.buckets_down = buckets_down
		self.top1_share = top1_share
		self.top10_share = top10_share

class EcdsaSignature:
	"""ECDSA recoverable signature (secp256k1) returned by external signers"""
	def __init__(self, r: bytes, s: bytes, v: int):
		self.r = r
		self.s = s
		self.v = v

class StreamError:
	"""ABS type StreamError"""
	def __init__(self, kind: StreamErrorKind, message: str, retry_after_ms: i64 | None):
		self.kind = kind
		self.message = message
		self.retry_after_ms = retry_after_ms

class SubscriptionAck:
	"""ABS type SubscriptionAck"""
	def __init__(self, subscription_id: str, stream: str, generation: int, stale_after_ms: int):
		self.subscription_id = subscription_id
		self.stream = stream
		self.generation = generation
		self.stale_after_ms = stale_after_ms

class StreamHeartbeat:
	"""ABS type StreamHeartbeat"""
	def __init__(self, stream: str, exchange_ts_ms: int, receive_ts_ms: int, sequence: int):
		self.stream = stream
		self.exchange_ts_ms = exchange_ts_ms
		self.receive_ts_ms = receive_ts_ms
		self.sequence = sequence

class Candle:
	"""ABS type Candle"""
	def __init__(self, symbol: str, interval_ms: int, open_ts_ms: int, close_ts_ms: int, exchange_ts_ms: int, receive_ts_ms: int, open: str, high: str, low: str, close: str, volume: str, closed: bool, sequence: int):
		self.symbol = symbol
		self.interval_ms = interval_ms
		self.open_ts_ms = open_ts_ms
		self.close_ts_ms = close_ts_ms
		self.exchange_ts_ms = exchange_ts_ms
		self.receive_ts_ms = receive_ts_ms
		self.open = open
		self.high = high
		self.low = low
		self.close = close
		self.volume = volume
		self.closed = closed
		self.sequence = sequence

class MissingRange:
	"""ABS type MissingRange"""
	def __init__(self, from_ts_ms: int, to_ts_ms: int):
		self.from_ts_ms = from_ts_ms
		self.to_ts_ms = to_ts_ms

class WarmupValidity:
	"""ABS type WarmupValidity"""
	def __init__(self, complete: bool, percent: str, missing_count: int, missing_ranges: list[MissingRange], request_id: str):
		self.complete = complete
		self.percent = percent
		self.missing_count = missing_count
		self.missing_ranges = missing_ranges
		self.request_id = request_id

class Provenance:
	"""ABS type Provenance"""
	def __init__(self, spec_version: str, spec_sha256: str, converter_version: str, trading_yaml_version: str, trading_yaml_sha256: str):
		self.spec_version = spec_version
		self.spec_sha256 = spec_sha256
		self.converter_version = converter_version
		self.trading_yaml_version = trading_yaml_version
		self.trading_yaml_sha256 = trading_yaml_sha256

class TestServer(ABC):
	"""test server network connection"""
	@abstractmethod
	async def ping(self) -> Result<bool, String>:
		"""test ping"""
		pass

	@abstractmethod
	async def get_server_time(self) -> Result<i64, String>:
		"""get server local time"""
		pass


class GetMarketData(ABC):
	"""get market data such as symbol, price and volume"""
	@abstractmethod
	async def get_symbol(self) -> Result<Vec<String>, String>:
		"""get symbol, such as BTCUSD"""
		pass

	@abstractmethod
	async def get_price(self, symbol: str) -> Result<Decimal, String>:
		"""get mid-price of a symbol (e.g. BTCUSD -> 67000.0)"""
		pass

	@abstractmethod
	async def get_open_interest(self, symbol: str) -> Result<Decimal, String>:
		"""get current open interest for a symbol"""
		pass

	@abstractmethod
	async def get_asset_context(self, symbol: str) -> Result<AssetContext, String>:
		"""get snapshot of market metrics (OI, funding rate, mark price, 24h volume)"""
		pass

	@abstractmethod
	async def get_all_asset_contexts(self) -> Result<Vec<AssetContext>, String>:
		"""get all asset context snapshots in one call (prefer over repeated get_asset_context)"""
		pass

	@abstractmethod
	async def get_sz_decimals(self, symbol: str) -> Result<i32, String>:
		"""get the number of decimal places for order size for a symbol (static metadata)"""
		pass

	@abstractmethod
	async def get_all_sz_decimals(self) -> Result<HashMap<String, i32>, String>:
		"""get sz_decimals for all symbols in one call (prefer over repeated get_sz_decimals)"""
		pass

	@abstractmethod
	async def get_predicted_fundings(self) -> Result<Vec<PredictedFunding>, String>:
		"""get predicted funding rates for all symbols across all venues"""
		pass

	@abstractmethod
	async def get_l2_orderbook(self, symbol: str) -> Result<L2Snapshot, String>:
		"""get full L2 orderbook snapshot for a symbol (for initialization)"""
		pass


class ManageOrder(ABC):
	"""place, change, cancel order"""
	@abstractmethod
	async def place_order(self, symbol: str, side: OrderSide, price: str, volume: str, order_type: OrderType, time_in_force: TimeInForce, trigger_price: Decimal | None, reduce_only: bool, cloid: String | None) -> Result<OrderPlacement, String>:
		"""place order with optional client order ID for end-to-end tracking"""
		pass

	@abstractmethod
	async def change_order_by_cloid(self, cloid: int, price: str, volume: str) -> Result<i64, String>:
		"""change order"""
		pass

	@abstractmethod
	async def cancel_order_by_cloid(self, cloid: str) -> Result<(), String>:
		"""cancel order by cloid"""
		pass

	@abstractmethod
	async def cancel_all_order(self) -> Result<bool, String>:
		"""cancel all order regardless of cloid/symbol"""
		pass


class SubscribeMarketData(ABC):
	"""subscribe to streaming market data"""
	@abstractmethod
	async def subscribe_l2_update(self, symbol: str) -> AsyncIterator[Result<L2Update, String>]:
		"""subscribe to L2 orderbook updates for a symbol"""
		pass

	@abstractmethod
	async def subscribe_l2_snapshot(self, symbol: str) -> AsyncIterator[Result<L2Snapshot, String>]:
		"""subscribe to full L2 orderbook snapshots for a symbol"""
		pass

	@abstractmethod
	async def subscribe_fill(self, symbol: str) -> AsyncIterator[Result<Fill, String>]:
		"""subscribe to market fill events for a symbol"""
		pass

	@abstractmethod
	async def subscribe_asset_context(self, symbol: str) -> AsyncIterator[Result<AssetContext, String>]:
		"""subscribe to asset context updates (OI, funding rate, mark price, 24h volume)"""
		pass

	@abstractmethod
	async def subscribe_liquidation(self, user: str) -> AsyncIterator[Result<Liquidation, String>]:
		"""subscribe to liquidation events for a user address"""
		pass

	@abstractmethod
	async def unsubscribe_all(self) -> None:
		"""unsubscribe from all market data streams (graceful shutdown)"""
		pass


class GetAccountSnapshot(ABC):
	"""query authenticated account snapshot"""
	@abstractmethod
	async def get_positions(self) -> Result<Vec<Position>, String>:
		"""get current open positions"""
		pass

	@abstractmethod
	async def get_open_orders(self) -> Result<Vec<OpenOrder>, String>:
		"""get currently resting orders"""
		pass

	@abstractmethod
	async def get_balance(self) -> Result<Vec<AccountBalance>, String>:
		"""get all per-asset account balances with margin health"""
		pass

	@abstractmethod
	async def get_user_rate_limit(self) -> Result<UserRateLimit, String>:
		"""get user's address-level API rate limit budget (remaining requests, cumulative volume, cap)"""
		pass


class SubscribeUserEvents(ABC):
	"""subscribe to authenticated user account events"""
	@abstractmethod
	async def subscribe_user_fills(self) -> AsyncIterator[Result<UserFill, String>]:
		"""stream executions of the user's own orders"""
		pass

	@abstractmethod
	async def subscribe_order_updates(self) -> AsyncIterator[Result<OrderUpdate, String>]:
		"""stream order lifecycle updates"""
		pass

	@abstractmethod
	async def subscribe_funding_payments(self) -> AsyncIterator[Result<FundingPayment, String>]:
		"""stream funding payments applied to positions"""
		pass

	@abstractmethod
	async def subscribe_deposits(self) -> AsyncIterator[Result<Deposit, String>]:
		"""stream account deposit events"""
		pass

	@abstractmethod
	async def subscribe_withdrawals(self) -> AsyncIterator[Result<Withdrawal, String>]:
		"""stream account withdrawal events"""
		pass

	@abstractmethod
	async def subscribe_spot_balance(self) -> AsyncIterator[Result<Vec<AccountBalance>, String>]:
		"""subscribe to spot wallet balance updates for the registered user address (requires authentication)"""
		pass

	@abstractmethod
	async def subscribe_spot_balance_with_address(self, address: str) -> AsyncIterator[Result<Vec<AccountBalance>, String>]:
		"""subscribe to spot wallet balance updates for a specific address"""
		pass

	@abstractmethod
	async def unsubscribe_user_events(self) -> None:
		"""unsubscribe from all user event streams"""
		pass


class SubscribeMarketDataOps(ABC):
	"""operational helpers for market data subscriptions (unsubscribe)"""
	@abstractmethod
	async def unsubscribe_market_data(self, symbol: str) -> None:
		"""unsubscribe from market data streams for a symbol"""
		pass


class ListingEventSource(ABC):
	"""authoritative token lifecycle events (list/delist) straight from the exchange"""
	@abstractmethod
	async def get_listing_events(self) -> Result<Vec<ListingEvent>, String>:
		"""full listing/delist event stream; exchange is the single source of truth"""
		pass

	@abstractmethod
	async def get_current_universe(self) -> Result<Vec<SymbolStatus>, String>:
		"""tickers tradeable right now (with delist flag where the venue exposes it)"""
		pass


class SubscribeCandles(ABC):
	"""candle stream, ack first then snapshot-first stream (ABS-3)"""
	@abstractmethod
	async def subscribe_candles(self, symbol: str, interval_ms: int) -> Result<SubscriptionAck, StreamError>:
		"""subscribe ack, ready when Ok"""
		pass

	@abstractmethod
	async def subscribe_candle_stream(self, symbol: str, interval_ms: int) -> AsyncIterator[Result<Candle, StreamError>]:
		"""closed/open candle stream, typed errors"""
		pass


class WarmupSource(ABC):
	"""validity completeness, timestamp presence only (ABS-4)"""
	@abstractmethod
	async def validity(self, request_id: str, data_type: str, coins: list[str], from_ts_ms: int, to_ts_ms: int) -> Result<WarmupValidity, StreamError>:
		pass


class Exchange(ManageOrder, GetAccountSnapshot, SubscribeUserEvents, TestServer):
	"""typed account/order contract every venue implements; market data is NOT part (indexer single-source)"""
	@abstractmethod
	def venue_id(self) -> str:
		"""venue id as data"""
		pass

	@abstractmethod
	def environment(self) -> Environment:
		pass

	@abstractmethod
	def account_id(self) -> &str | None:
		pass

	@abstractmethod
	async def account_snapshot(self) -> Result<AccountSnapshot, ExchangeError>:
		pass

	@abstractmethod
	async def budget_snapshot(self) -> BudgetSnapshot:
		pass

	@abstractmethod
	async def verify_agent_approval(self, agent_id: str) -> Result<AgentApproval, ExchangeError>:
		"""fail-closed agent approval verification"""
		pass

	@abstractmethod
	def new_client_order_id(self) -> ClientOrderId:
		pass

	@abstractmethod
	def instrument_rules(self, sz_decimals: int) -> InstrumentRules:
		pass


class MarketDataVenue(GetMarketData, SubscribeMarketData, SubscribeCandles, ListingEventSource):
	"""combined market-data venue (ABS-6)"""
	@abstractmethod
	def venue_id(self) -> str:
		pass


class LiquidationMapSource(ABC):
	"""source serving the current liquidation map per symbol; None = no map built yet"""
	@abstractmethod
	def liquidation_map(self, symbol: str) -> &LiquidationMap | None:
		pass


class LiquidationPositionSource(ABC):
	"""source of sampled positions feeding liquidation-map builds"""
	@abstractmethod
	def liquidation_positions(self, symbol: str) -> list[LiqPosition]:
		pass


class ExternalSigner(ABC):
	"""external signer trait for hardware-backed or custom signing backends"""
	@abstractmethod
	async def sign_prehash(self, digest: bytes) -> Result<EcdsaSignature, String>:
		"""sign a 32-byte pre-computed hash"""
		pass

	@abstractmethod
	def signer_address(self) -> str:
		pass


