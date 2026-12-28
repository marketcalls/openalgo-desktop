//! Code shared by every broker adapter: the HTTP client, pacing, the symbol
//! resolver, OpenAlgo constants, history and master-contract helpers, and
//! the streaming contract.

pub mod book_read;
pub mod book_span;
pub mod de;
pub mod history;
pub mod http;
pub mod jwt;
pub mod mapping;
pub mod master_contract;
pub mod mcx_contracts;
pub mod mpp;
pub mod order_markets;
pub mod order_poll;
pub mod outcome;
pub mod position_read;
pub mod python;
pub mod ratelimit;
pub mod redact;
pub mod relay;
pub(crate) mod session_refusal;
pub mod sizes;
pub mod streaming;
pub mod symbols;
pub mod underlying;

pub use mapping::{Action, Exchange, InvalidConstant, OrderStatus, PriceType, Product, Validity};
pub use streaming::{
    BrokerFeed, FeedEvent, FeedMode, FeedSubscription, MarketEvent, NormalizedDepth,
    NormalizedTick, OrderUpdate,
};
pub use symbols::{ContractQuery, SymToken, SymbolGeneration, SymbolResolver};
