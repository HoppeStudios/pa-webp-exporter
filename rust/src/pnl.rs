use crate::model::Fill;
use anyhow::{ensure, Result};
use serde::Serialize;
use std::collections::VecDeque;
#[derive(Clone, Debug)]
struct Lot {
    direction: i64,
    quantity: i64,
    price: f64,
    timestamp: i64,
}
#[derive(Clone, Debug, Serialize)]
pub struct Match {
    pub account_id: i64,
    pub entry: i64,
    pub entry_price: f64,
    pub exit: i64,
    pub exit_price: f64,
    pub quantity: i64,
    pub gain: f64,
}
#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct State {
    pub realized: f64,
    pub unrealized: f64,
    pub fees: f64,
    pub total: f64,
    pub position: i64,
}
impl State {
    pub fn points(self, point_value: f64) -> Self {
        Self {
            realized: self.realized / point_value,
            unrealized: self.unrealized / point_value,
            fees: self.fees / point_value,
            total: self.total / point_value,
            position: self.position,
        }
    }
}
#[derive(Clone, Debug)]
pub struct Book {
    lots: VecDeque<Lot>,
    pub realized: f64,
    pub fees: f64,
    pv: f64,
    pub matches: Vec<Match>,
}
impl Book {
    pub fn new(pv: f64) -> Self {
        Self {
            lots: VecDeque::new(),
            realized: 0.,
            fees: 0.,
            pv,
            matches: vec![],
        }
    }
    pub fn position(&self) -> i64 {
        self.lots.iter().map(|l| l.quantity * l.direction).sum()
    }
    pub fn apply(&mut self, f: &Fill) -> Result<()> {
        ensure!(
            f.quantity > 0
                && [-1, 1].contains(&f.direction)
                && f.price.is_finite()
                && f.fees.is_finite(),
            "Invalid recorded fill"
        );
        ensure!(
            !self.lots.is_empty() || f.is_entry,
            "Exit has no recorded entry cost; select Price only"
        );
        let mut remaining = f.quantity;
        while remaining > 0
            && self
                .lots
                .front()
                .is_some_and(|l| l.direction != f.direction)
        {
            let lot = self.lots.front_mut().unwrap();
            let q = remaining.min(lot.quantity);
            let gain = q as f64 * (f.price - lot.price) * lot.direction as f64 * self.pv;
            self.realized += gain;
            self.matches.push(Match {
                account_id: f.account_id,
                entry: lot.timestamp,
                entry_price: lot.price,
                exit: f.timestamp,
                exit_price: f.price,
                quantity: q,
                gain,
            });
            remaining -= q;
            lot.quantity -= q;
            if lot.quantity == 0 {
                self.lots.pop_front();
            }
        }
        if remaining > 0 {
            self.lots.push_back(Lot {
                direction: f.direction,
                quantity: remaining,
                price: f.price,
                timestamp: f.timestamp,
            })
        };
        self.fees += f.fees;
        if let Some(position) = f.position_after {
            ensure!(
                self.position().abs() == position.abs(),
                "Execution history disagrees with recorded position; select Price only"
            )
        };
        Ok(())
    }
    pub fn unrealized(&self, mark: f64) -> f64 {
        self.lots
            .iter()
            .map(|l| l.quantity as f64 * (mark - l.price) * l.direction as f64 * self.pv)
            .sum()
    }
}
pub struct Pnl {
    book: Book,
    fills: Vec<Fill>,
    cursor: usize,
    base: State,
    last: i64,
}
impl Pnl {
    pub fn new(mut fills: Vec<Fill>, begin: i64, mark: f64, pv: f64) -> Result<Self> {
        fills.sort_by_key(|f| (f.timestamp, f.key));
        let mut book = Book::new(pv);
        let mut cursor = 0;
        while cursor < fills.len() && fills[cursor].timestamp < begin {
            book.apply(&fills[cursor])?;
            cursor += 1
        }
        let base = State {
            realized: book.realized,
            unrealized: book.unrealized(mark),
            fees: book.fees,
            ..Default::default()
        };
        Ok(Self {
            book,
            fills,
            cursor,
            base,
            last: begin - 1,
        })
    }
    pub fn advance(&mut self, stamp: i64, mark: f64) -> Result<State> {
        ensure!(stamp >= self.last, "P&L clock reversed");
        while self.cursor < self.fills.len() && self.fills[self.cursor].timestamp <= stamp {
            self.book.apply(&self.fills[self.cursor])?;
            self.cursor += 1
        }
        self.last = stamp;
        let realized = self.book.realized - self.base.realized;
        let unrealized = self.book.unrealized(mark) - self.base.unrealized;
        let fees = self.book.fees - self.base.fees;
        Ok(State {
            realized,
            unrealized,
            fees,
            total: realized + unrealized - fees,
            position: self.book.position(),
        })
    }
    pub fn matches(self) -> Vec<Match> {
        self.book.matches
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn f(t: i64, p: f64, q: i64, d: i64, entry: bool, position: i64) -> Fill {
        Fill {
            account_id: 0,
            account_name: String::new(),
            account_kind: crate::model::AccountKind::Unknown,
            timestamp: t,
            price: p,
            quantity: q,
            direction: d,
            fees: 0.,
            key: t,
            is_entry: entry,
            position_after: Some(position),
        }
    }
    #[test]
    fn scaled_entries_and_flat_exit() {
        let mut b = Book::new(2.);
        for fill in [
            f(1, 100., 1, 1, true, 1),
            f(2, 110., 1, 1, true, 2),
            f(3, 120., 1, 1, true, 3),
            f(4, 150., 3, -1, false, 0),
        ] {
            b.apply(&fill).unwrap()
        }
        assert_eq!(b.realized, 240.);
        assert_eq!(b.position(), 0);
    }
    #[test]
    fn carried_short_and_fees() {
        let fills = vec![f(1, 100., 2, -1, true, -2), f(20, 90., 1, 1, false, -1)];
        let mut p = Pnl::new(fills, 10, 95., 2.).unwrap();
        assert_eq!(p.advance(10, 95.).unwrap().total, 0.);
        assert_eq!(p.advance(20, 90.).unwrap().total, 20.);
    }
    #[test]
    fn unknown_basis_refused() {
        assert!(Book::new(2.).apply(&f(1, 100., 1, -1, false, 0)).is_err())
    }
    #[test]
    fn partial_exit_and_reversal() {
        let mut b = Book::new(2.);
        b.apply(&f(1, 100., 2, 1, true, 2)).unwrap();
        b.apply(&f(2, 110., 3, -1, false, -1)).unwrap();
        assert_eq!(b.realized, 40.);
        assert_eq!(b.position(), -1);
        assert_eq!(b.unrealized(105.), 10.);
    }
}
