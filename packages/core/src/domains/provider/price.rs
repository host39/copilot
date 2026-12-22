//! What a model's tokens cost, for answers whose provider reports no cost.

use crate::domains::chat::Usage;
use crate::shared::errors::{DomainError, DomainResult};

const PER_MILLION: f64 = 1_000_000.0;

/// US dollars per million tokens, from the providers file. Cache prices that are not given take
/// the input price.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Price {
    pub input: f64,
    /// Reasoning tokens are output tokens.
    pub output: f64,
    pub cache_read: Option<f64>,
    pub cache_write: Option<f64>,
}

impl Price {
    pub fn check(self) -> DomainResult<Self> {
        let given = [
            Some(self.input),
            Some(self.output),
            self.cache_read,
            self.cache_write,
        ];
        if given
            .into_iter()
            .flatten()
            .all(|value| value.is_finite() && value >= 0.0)
        {
            Ok(self)
        } else {
            Err(DomainError::validation(
                "Prices are US dollars per million tokens, zero or more.",
            ))
        }
    }

    /// The cost of `usage`. `input_tokens` is the whole prompt, cache reads and writes included,
    /// and `output_tokens` includes reasoning, as every adapter reports them. `None` unless both
    /// counts were reported: half a cost would read as a whole one.
    pub fn cost(&self, usage: &Usage) -> Option<f64> {
        let input = usage.input_tokens?;
        let output = usage.output_tokens?;
        let read = usage.cache_read_tokens.unwrap_or(0).min(input);
        let written = usage.cache_write_tokens.unwrap_or(0).min(input - read);
        let total = f64::from(input - read - written) * self.input
            + f64::from(read) * self.cache_read.unwrap_or(self.input)
            + f64::from(written) * self.cache_write.unwrap_or(self.input)
            + f64::from(output) * self.output;
        Some(total / PER_MILLION)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PRICE: Price = Price {
        input: 3.0,
        output: 15.0,
        cache_read: Some(0.3),
        cache_write: Some(3.75),
    };

    fn usage(input: u32, output: u32, read: Option<u32>, written: Option<u32>) -> Usage {
        Usage {
            input_tokens: Some(input),
            output_tokens: Some(output),
            reasoning_tokens: Some(output / 2),
            cache_read_tokens: read,
            cache_write_tokens: written,
        }
    }

    fn close(actual: Option<f64>, expected: f64) {
        let actual = actual.expect("a cost");
        assert!((actual - expected).abs() < 1e-9, "{actual} != {expected}");
    }

    #[test]
    fn counts_each_kind_of_token_once() {
        close(PRICE.cost(&usage(1_000_000, 0, None, None)), 3.0);
        close(PRICE.cost(&usage(0, 1_000_000, None, None)), 15.0);
        // 200k uncached, 700k read, 100k written, 10k out (its reasoning is part of it).
        close(
            PRICE.cost(&usage(1_000_000, 10_000, Some(700_000), Some(100_000))),
            0.6 + 0.21 + 0.375 + 0.15,
        );
    }

    #[test]
    fn cache_tokens_without_a_price_cost_what_input_does() {
        let price = Price {
            cache_read: None,
            cache_write: None,
            ..PRICE
        };
        close(
            price.cost(&usage(1_000_000, 0, Some(400_000), Some(100_000))),
            3.0,
        );
    }

    #[test]
    fn counts_that_do_not_add_up_never_go_below_zero() {
        close(PRICE.cost(&usage(100, 0, Some(500), Some(500))), 0.000_03);
    }

    #[test]
    fn half_a_usage_has_no_cost() {
        let missing = Usage {
            output_tokens: None,
            ..usage(10, 10, None, None)
        };
        assert_eq!(PRICE.cost(&missing), None);
        assert_eq!(PRICE.cost(&Usage::default()), None);
    }

    #[test]
    fn refuses_prices_that_are_not_amounts() {
        assert!(PRICE.check().is_ok());
        for bad in [-1.0, f64::NAN, f64::INFINITY] {
            assert!(
                Price {
                    input: bad,
                    ..PRICE
                }
                .check()
                .is_err()
            );
            assert!(
                Price {
                    cache_read: Some(bad),
                    ..PRICE
                }
                .check()
                .is_err()
            );
        }
    }
}
