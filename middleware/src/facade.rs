//! ABS-9: one `GuilderClient` facade, REST/WS separate inside it.
//!
//! Consumers hold a single [`GuilderClient`]; the REST client and the WS
//! client stay separate fields with separate lifecycles inside the facade
//! (reachable via [`GuilderClient::rest`]/[`GuilderClient::ws`] and their
//! `_mut` counterparts, separable via [`GuilderClient::into_parts`]).
//!
//! Provenance is verified fail-closed: any field mismatch, or any empty
//! provenance field on either side, is an error — never a warning.

use std::fmt;

use crate::MiddlewareConfig;
use guilder_abstraction::{Provenance, TRADING_YAML_SHA256, TRADING_YAML_VERSION};
#[cfg(test)]
use guilder_abstraction::BackpressurePolicy;
fn provenance_complete(p:&Provenance)->bool{![&p.spec_version,&p.spec_sha256,&p.converter_version,&p.trading_yaml_version,&p.trading_yaml_sha256].iter().any(|v|v.is_empty())}
/// Facade construction / provenance failures. All fail-closed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FacadeError {
    /// Missing/invalid config: boot fail, stay down.
    InvalidConfig(String),
    /// Provenance mismatch (or incomplete provenance on either side).
    ProvenanceMismatch {
        expected: Box<Provenance>,
        actual: Box<Provenance>,
    },
}

impl fmt::Display for FacadeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FacadeError::InvalidConfig(msg) => write!(f, "invalid middleware config: {msg}"),
            FacadeError::ProvenanceMismatch { expected, actual } => write!(
                f,
                "provenance mismatch: expected {expected:?}, actual {actual:?}"
            ),
        }
    }
}

impl std::error::Error for FacadeError {}

/// One facade over a venue's REST and WS clients (ABS-9).
///
/// `rest` and `ws` are separate fields with separate lifecycles: either
/// can be borrowed, mutated or taken out ([`Self::into_parts`]) without
/// touching the other. The facade owns the shared [`MiddlewareConfig`] and the
/// [`Provenance`] both transports were built from.
#[derive(Clone, Debug)]
pub struct GuilderClient<R, W> {
    rest: R,
    ws: W,
    config: MiddlewareConfig,
    provenance: Provenance,
}

impl<R, W> GuilderClient<R, W> {
    /// Build the facade. Fails closed on invalid config or incomplete
    /// provenance — a client of unknown origin does not boot.
    pub fn new(
        rest: R,
        ws: W,
        config: MiddlewareConfig,
        provenance: Provenance,
    ) -> Result<Self, FacadeError> {
        // Pin to the trading.yaml this binary was generated from: a
        // self-consistent provenance for a *different* yaml must not boot.
        if !provenance_complete(&provenance)
            || provenance.trading_yaml_version != TRADING_YAML_VERSION
            || provenance.trading_yaml_sha256 != TRADING_YAML_SHA256
        {
            return Err(FacadeError::ProvenanceMismatch {
                expected: Box::new(provenance.clone()),
                actual: Box::new(provenance),
            });
        }
        Ok(Self {
            rest,
            ws,
            config,
            provenance,
        })
    }

    pub fn rest(&self) -> &R {
        &self.rest
    }

    pub fn rest_mut(&mut self) -> &mut R {
        &mut self.rest
    }

    pub fn ws(&self) -> &W {
        &self.ws
    }

    pub fn ws_mut(&mut self) -> &mut W {
        &mut self.ws
    }

    pub fn config(&self) -> &MiddlewareConfig {
        &self.config
    }

    pub fn provenance(&self) -> &Provenance {
        &self.provenance
    }

    /// Fail-closed provenance check: exact equality of all five fields,
    /// and both sides complete. Anything else is `Err`.
    pub fn verify_provenance(&self, expected: &Provenance) -> Result<(), FacadeError> {
        if provenance_complete(expected) && provenance_complete(&self.provenance) && &self.provenance == expected
        {
            Ok(())
        } else {
            Err(FacadeError::ProvenanceMismatch {
                expected: Box::new(expected.clone()),
                actual: Box::new(self.provenance.clone()),
            })
        }
    }

    /// Split the facade back into its separate parts.
    pub fn into_parts(self) -> (R, W, MiddlewareConfig, Provenance) {
        (self.rest, self.ws, self.config, self.provenance)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provenance() -> Provenance {
        Provenance {
            spec_version: "1.2.3".to_string(),
            spec_sha256: "a".repeat(64),
            converter_version: "0.1.0".to_string(),
            trading_yaml_version: TRADING_YAML_VERSION.to_string(),
            trading_yaml_sha256: TRADING_YAML_SHA256.to_string(),
        }
    }

    fn config() -> MiddlewareConfig {
        MiddlewareConfig::new(5_000, vec![0, 1_000, 5_000], 1024, BackpressurePolicy::Lossless)
            .unwrap()
    }

    fn client() -> GuilderClient<String, String> {
        GuilderClient::new(
            "rest".to_string(),
            "ws".to_string(),
            config(),
            provenance(),
        )
        .unwrap()
    }

    #[test]
    fn rest_and_ws_are_separate_fields() {
        let mut c = client();
        c.rest_mut().push_str("-mutated");
        assert_eq!(c.rest(), "rest-mutated");
        assert_eq!(c.ws(), "ws", "mutating REST must not touch WS");
        let (rest, ws, cfg, prov) = c.into_parts();
        assert_eq!((rest.as_str(), ws.as_str()), ("rest-mutated", "ws"));
        assert_eq!(cfg, config());
        assert_eq!(prov, provenance());
    }

    #[test]
    fn provenance_exact_match_verifies() {
        assert!(client().verify_provenance(&provenance()).is_ok());
        assert_eq!(client().provenance(), &provenance());
    }

    #[test]
    fn provenance_any_field_mismatch_fails_closed() {
        let c = client();
        let mut variants = Vec::new();
        let mut p = provenance();
        p.spec_version = "9.9.9".to_string();
        variants.push(p);
        let mut p = provenance();
        p.spec_sha256 = "c".repeat(64);
        variants.push(p);
        let mut p = provenance();
        p.converter_version = "9.9.9".to_string();
        variants.push(p);
        let mut p = provenance();
        p.trading_yaml_version = "9.9.9".to_string();
        variants.push(p);
        let mut p = provenance();
        p.trading_yaml_sha256 = "d".repeat(64);
        variants.push(p);
        for expected in variants {
            match c.verify_provenance(&expected) {
                Err(FacadeError::ProvenanceMismatch { expected: e, actual }) => {
                    assert_eq!(*e, expected);
                    assert_eq!(*actual, provenance());
                }
                other => panic!("mismatch must fail closed, got {other:?}"),
            }
        }
    }

    #[test]
    fn empty_provenance_never_verifies_and_never_boots() {
        let empty = Provenance {
            spec_version: String::new(),
            spec_sha256: String::new(),
            converter_version: String::new(),
            trading_yaml_version: String::new(),
            trading_yaml_sha256: String::new(),
        };
        assert!(client().verify_provenance(&empty).is_err());
        assert!(
            GuilderClient::new("r", "w", config(), empty).is_err(),
            "incomplete provenance must fail closed at construction"
        );
    }

    #[test]
    fn wrong_trading_yaml_hash_never_boots_even_if_self_consistent() {
        let mut p = provenance();
        p.trading_yaml_sha256 = "b".repeat(64);
        assert!(GuilderClient::new("r", "w", config(), p).is_err());
        let mut p = provenance();
        p.trading_yaml_version = "0.1.0".to_string();
        assert!(GuilderClient::new("r", "w", config(), p).is_err());
    }

    #[test]
    fn invalid_config_fails_closed_no_defaults() {
        for bad in [
            MiddlewareConfig::new(0, vec![0], 1, BackpressurePolicy::Coalescible),
            MiddlewareConfig::new(-1, vec![0], 1, BackpressurePolicy::Coalescible),
            MiddlewareConfig::new(1, vec![], 1, BackpressurePolicy::Coalescible),
            MiddlewareConfig::new(1, vec![-5], 1, BackpressurePolicy::Coalescible),
            MiddlewareConfig::new(1, vec![0], 0, BackpressurePolicy::Coalescible),
        ] { assert!(bad.is_err()); }
    }
}
