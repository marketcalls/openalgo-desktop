//! The product the book keeps an order under: the one of its position.
//!
//! A strategy's leg and the position book meet by their product, and a broker
//! may show another than the order named. Nubra calls all that is carried
//! CNC, and Motilal Oswal carries every F&O order, so one sent as MIS is an
//! NRML position there. Kept under the word of the order, the leg would be in
//! no position: a close would not end it, and the strategy would sell a second
//! time what is gone. So a Live order and a close are kept under the word that
//! the broker's books have for them (`OrderGateway::book_product`). The
//! sandbox keeps a position for each product, and so does its book.

use super::super::dispatch::{OrderGateway, RunMode};
use super::figures::Contract;
use super::rows;
use super::StrategyBook;
use crate::brokers::common::mapping::{position_product, Product};
use crate::error::Result;
use rusqlite::Connection;
use std::sync::Arc;

/// The words an order can have for its product.
const WORDS: [&str; 3] = [
    Product::Mis.as_str(),
    Product::Nrml.as_str(),
    Product::Cnc.as_str(),
];

/// A product as the position book of a mode has it.
pub(super) struct Kept {
    pub product: String,
    /// The other words that name the same position on that exchange.
    others: Vec<&'static str>,
}

impl StrategyBook {
    /// Keep Live orders under the products of the broker that is signed in,
    /// which `gateway` knows.
    pub fn with_gateway(mut self, gateway: Arc<dyn OrderGateway>) -> Self {
        self.gateway = Some(gateway);
        self
    }

    /// Asked before the book is locked: the answer comes from the broker's
    /// session.
    pub(super) fn kept(&self, mode: RunMode, exchange: &str, product: &str) -> Kept {
        if mode == RunMode::Sandbox {
            return Kept {
                product: product.into(),
                others: Vec::new(),
            };
        }
        let shown = |word: &str| match &self.gateway {
            Some(gateway) => gateway.book_product(mode, exchange, word),
            None => position_product(exchange, word).to_string(),
        };
        let product = shown(product);
        let another = |word: &&str| **word != *product && shown(word) == product;
        Kept {
            others: WORDS.into_iter().filter(another).collect(),
            product,
        }
    }

    /// Bring what the strategies hold in a contract under another word for
    /// its position to the leg under the right one. An older version kept it
    /// under the word of the order.
    ///
    /// Only what is held now moves. An MIS leg of an earlier day is flat, as
    /// it was at a broker that closes MIS: nothing says which broker had it.
    /// What a leg made or lost stays with it.
    pub(super) fn gather(
        &self,
        conn: &Connection,
        (symbol, exchange): (&str, &str),
        kept: &Kept,
        mode: RunMode,
    ) -> Result<()> {
        let (today, now) = (self.today(), self.stamp());
        for word in &kept.others {
            let under = (symbol.into(), exchange.into(), word.to_string());
            for mut leg in rows::legs_in(conn, &under, mode)? {
                let (quantity, average) = leg.figures.held(&leg.contract, &today);
                if leg.undecided() || quantity == 0.0 {
                    continue;
                }
                let right = Contract {
                    product: kept.product.clone(),
                    ..leg.contract.clone()
                };
                self.book_into_leg(conn, &right, mode, quantity, average)?;
                (leg.figures.quantity, leg.figures.average_price) = (0.0, 0.0);
                leg.save(conn, mode, &now)?;
            }
        }
        Ok(())
    }
}
