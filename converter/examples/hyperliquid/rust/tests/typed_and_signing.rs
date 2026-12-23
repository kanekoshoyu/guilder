//! Hand-written tests beside the generated crate (NOT generated):
//! typed payload dispatch, unknown enum/field preservation, and the
//! generated signing module against the hand-written client's
//! known-answer EIP-712 digests. No network, no funds, testnet
//! source string only for the signing vector.

use exchange_collection_hyperliquid::models::{
    GetInfoOrOrdersRequest, GetInfoOrOrdersResponse, InfoRequestType, InfoRequestTypeKnown,
};
use exchange_collection_hyperliquid::signing::{
    action_msgpack, eip712_digest, sign_l1_action, Network,
};
use exchange_collection_hyperliquid::ws_models::WsEvent;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[test]
fn info_request_dispatches_on_type_and_preserves_unknown() {
    let meta: GetInfoOrOrdersRequest =
        serde_json::from_value(serde_json::json!({"type": "meta"})).unwrap();
    assert!(matches!(meta, GetInfoOrOrdersRequest::MetaRequest(_)));

    let orders: GetInfoOrOrdersRequest =
        serde_json::from_value(serde_json::json!({"type": "openOrders", "user": "0xabc"})).unwrap();
    assert!(matches!(
        orders,
        GetInfoOrOrdersRequest::OpenOrdersRequest(_)
    ));

    // Unmodelled info type: preserved verbatim, never a decode crash.
    let unknown: GetInfoOrOrdersRequest =
        serde_json::from_value(serde_json::json!({"type": "futureType", "x": 1})).unwrap();
    match unknown {
        GetInfoOrOrdersRequest::Unknown(value) => {
            assert_eq!(value["type"], "futureType");
            assert_eq!(value["x"], 1);
        }
        other => panic!("expected Unknown, got {other:?}"),
    }
}

#[test]
fn meta_response_dispatches_to_meta_not_all_mids() {
    let response: GetInfoOrOrdersResponse = serde_json::from_value(serde_json::json!({
        "universe": [{
            "name": "BTC", "szDecimals": 5, "maxLeverage": 50,
            "onlyIsolated": false, "futureField": true
        }],
        "futureTopLevel": 7
    }))
    .unwrap();
    match response {
        GetInfoOrOrdersResponse::MetaResponse(meta) => {
            let universe = meta.universe.unwrap();
            assert_eq!(universe[0].name.as_deref(), Some("BTC"));
            // Unknown fields are ignored (no flatten `extra`:
            // flatten buffers hot structs and breaks MsgPack).
        }
        other => panic!("expected MetaResponse, got {other:?}"),
    }
}

#[test]
fn unknown_enum_value_preserved() {
    let known: InfoRequestType = serde_json::from_value(serde_json::json!("meta")).unwrap();
    assert_eq!(known, InfoRequestType::Known(InfoRequestTypeKnown::Meta));
    let unknown: InfoRequestType =
        serde_json::from_value(serde_json::json!("brandNewType")).unwrap();
    assert_eq!(unknown, InfoRequestType::Unknown("brandNewType".into()));
    assert_eq!(
        serde_json::to_value(&unknown).unwrap(),
        serde_json::json!("brandNewType")
    );
}

#[test]
fn ws_event_dispatches_l2book_and_preserves_unknown_channel() {
    let json = r#"{"channel":"l2Book","data":{"coin":"BTC","levels":[[{"px":"100","sz":"1","n":2}],[{"px":"101","sz":"3","n":1}]],"time":123}}"#;
    let event = WsEvent::from_json_str(json).unwrap();
    match &event {
        WsEvent::L2Book(book) => {
            assert_eq!(book.data.coin, "BTC");
            assert_eq!(book.data.levels[0][0].px, "100");
            assert_eq!(book.data.levels[1][0].sz, "3");
        }
        other => panic!("expected L2Book, got {other:?}"),
    }

    // Same typed struct, packed form: JSON -> typed -> MsgPack
    // -> typed -> JSON round-trips.
    let packed = event.to_msgpack_vec().unwrap();
    assert!(packed.len() < json.len());
    let unpacked = WsEvent::from_msgpack_slice(&packed).unwrap();
    assert_eq!(unpacked, event);
    assert_eq!(
        WsEvent::from_json_str(&unpacked.to_json_string().unwrap()).unwrap(),
        event
    );

    let unknown = WsEvent::from_json_str(r#"{"channel":"futureChannel","data":{"x":1}}"#).unwrap();
    assert!(matches!(unknown, WsEvent::Unknown(_)));
}

#[test]
fn signing_digest_matches_handwritten_known_answers() {
    // Same action/nonce as client/guilder-client-hyperliquid
    // msgpack_tests::test_eip712_digest_known_answers (digests
    // generated with the official Python SDK, recovery-verified).
    let action = serde_json::json!({
        "type": "order",
        "orders": [{
            "a": 1, "b": true, "p": "1500.5", "s": "0.05",
            "r": false, "t": {"limit": {"tif": "Gtc"}}
        }],
        "grouping": "na"
    });
    let nonce: u64 = 1758572400123;
    let msgpack = action_msgpack(&action).unwrap();

    let mainnet = eip712_digest(&msgpack, nonce, None, None, "a").unwrap();
    assert_eq!(
        hex(&mainnet),
        "28cd97dd515629633af463bd7edaab14e61b3941b638d410c317cac7e0aed860"
    );
    let testnet = eip712_digest(&msgpack, nonce, None, None, Network::Testnet.source()).unwrap();
    assert_eq!(
        hex(&testnet),
        "d452e53f806773ca6d7ab5d10147518bff0d8b64a4404dcb062e3d2fb3d85c0b"
    );
    assert_eq!(Network::Mainnet.source(), "a");
    assert_eq!(Network::Testnet.source(), "b");
}

#[test]
fn signing_is_deterministic_rfc6979() {
    let action = serde_json::json!({
        "type": "order",
        "orders": [{
            "a": 1, "b": true, "p": "1500.5", "s": "0.05",
            "r": false, "t": {"limit": {"tif": "Gtc"}}
        }],
        "grouping": "na"
    });
    // Throwaway test key (private key = 1); never funded, testnet only.
    let key = "0000000000000000000000000000000000000000000000000000000000000001";
    let first = sign_l1_action(&action, 1758572400123, None, None, Network::Testnet, key).unwrap();
    let second = sign_l1_action(&action, 1758572400123, None, None, Network::Testnet, key).unwrap();
    assert_eq!(first, second);
    assert!(first.r.starts_with("0x") && first.r.len() == 66);
    assert!(first.s.starts_with("0x") && first.s.len() == 66);
    assert!(first.v == 27 || first.v == 28);
    println!("testnet signature vector: {first:?}");
}

#[test]
fn models_json_msgpack_round_trip_same_struct() {
    use exchange_collection_hyperliquid::models;
    let meta: models::MetaResponse =
        models::from_json(r#"{"universe":[{"name":"BTC","szDecimals":5,"maxLeverage":50}]}"#)
            .unwrap();
    let packed = models::to_msgpack(&meta).unwrap();
    let unpacked: models::MetaResponse = models::from_msgpack(&packed).unwrap();
    assert_eq!(unpacked, meta);
    assert_eq!(
        models::from_json::<models::MetaResponse>(&models::to_json(&unpacked).unwrap()).unwrap(),
        meta
    );
}
