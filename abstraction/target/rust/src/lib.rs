//! GENERATED from abstraction/trading.yaml by abstraction/codegen.
//! Do not edit: trading.yaml is the only source; there are no
//! hand-written modules beside the generated file. The
//! `exchange`/`liquidation` modules below are generated
//! re-exports of the single generated file, restoring the
//! 0.1.29 module paths with no hand-written code.

pub mod guilder_abstraction;
pub use guilder_abstraction::*;

/// Typed exchange surface (supertrait, handle, snapshot/ledger/error/budget/agent-approval/cloid/instrument-rules).
pub mod exchange {
    pub use crate::guilder_abstraction::{
        PERP_LEDGER_TOKEN,
        Environment,
        LedgerKind,
        LedgerBalance,
        is_perp_ledger_row,
        AccountSnapshot,
        ExchangeError,
        BudgetSnapshot,
        AgentApproval,
        ClientOrderId,
        InstrumentRules,
        Exchange,
        ExchangeHandle,
    };
}

/// Liquidation map data types + source traits (compute in core).
pub mod liquidation {
    pub use crate::guilder_abstraction::{
        PositionSide,
        Flow,
        LiqPosition,
        MarkInfo,
        LiquidationMap,
        LiquidationMapSource,
        LiquidationPositionSource,
    };
}
