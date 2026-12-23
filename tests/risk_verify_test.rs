use xhs_search::risk_verify::{QrScanState, extract_rid, parse_qr_init, parse_qr_status, qr_init_body};
use serde_json::json;

#[test]
fn parse_qr_init_handles_url_and_rid_and_rejects_40001() {
    let v1 = json!({"code": 0, "data": {"qrUrl": "https://xhslink.com/a/123"}});
    assert_eq!(parse_qr_init(&v1).unwrap(), "https://xhslink.com/a/123");
    let v2 = json!({"code": 0, "data": {"rid": "r-999"}});
    let u = parse_qr_init(&v2).unwrap();
    assert!(u.contains("rid=r-999"));
    assert_eq!(extract_rid(&v2).as_deref(), Some("r-999"));
    let v3 = json!({"code": 40001, "msg": "为了保护账号安全"});
    assert!(parse_qr_init(&v3).unwrap_err().contains("40001"));
}

#[test]
fn parse_qr_status_maps_codes() {
    assert_eq!(parse_qr_status(&json!({"data": {"status": 1}})), QrScanState::Waiting);
    assert_eq!(parse_qr_status(&json!({"data": {"status": 2}})), QrScanState::Waiting);
    assert_eq!(parse_qr_status(&json!({"data": {"status": 4}})), QrScanState::Passed);
    assert_eq!(parse_qr_status(&json!({"data": {"status": 5}})), QrScanState::Failed);
    assert_eq!(parse_qr_status(&json!({"data": {"status": "4"}})), QrScanState::Passed);
}

#[test]
fn qr_init_body_carries_verify_fields() {
    let b = qr_init_body("vt-1", "124", "471");
    assert_eq!(b["verifyUuid"], "vt-1");
    assert_eq!(b["verifyType"], 124);
    assert_eq!(b["verifyBiz"], 471);
    assert!(b.get("sourceSite").is_some());
}
