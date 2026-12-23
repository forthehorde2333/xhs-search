use xhs_search::error::{ErrorKind, classify_response, exit_code_of};

#[test]
fn http_461_is_risk_blocked_and_reads_verify_headers() {
    let headers = vec![
        ("verifytype".to_string(), "1".to_string()),
        ("verifyuuid".to_string(), "vt-123".to_string()),
    ];
    let e = classify_response(461, "{}", &headers).unwrap_err();
    assert_eq!(e.kind, ErrorKind::RiskBlocked);
    assert_eq!(exit_code_of(&e), 5);
    assert_eq!(e.verify_type.as_deref(), Some("1"));
    assert_eq!(e.verify_uuid.as_deref(), Some("vt-123"));
}

#[test]
fn http_471_is_risk_blocked_exit_5() {
    let e = classify_response(471, "captcha required", &[]).unwrap_err();
    assert_eq!(exit_code_of(&e), 5);
}

#[test]
fn code_negative_100_is_login_expired_exit_3() {
    let e = classify_response(200, r#"{"code":-100,"success":false,"msg":"未登录"}"#, &[]).unwrap_err();
    assert_eq!(e.kind, ErrorKind::LoginExpired);
    assert_eq!(exit_code_of(&e), 3);
}

#[test]
fn codes_300012_and_300015_are_risk_blocked_exit_5() {
    for c in [300012, 300015] {
        let body = format!(r#"{{"code":{c},"success":false,"msg":"IP blocked"}}"#);
        let e = classify_response(200, &body, &[]).unwrap_err();
        assert_eq!(e.kind, ErrorKind::RiskBlocked, "code {c} should be RiskBlocked");
        assert_eq!(exit_code_of(&e), 5);
    }
}

#[test]
fn generic_business_failure_is_exit_1() {
    let e = classify_response(200, r#"{"code":-1,"success":false,"msg":"操作太频繁"}"#, &[]).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Business);
    assert_eq!(exit_code_of(&e), 1);
    assert_eq!(e.message, "操作太频繁");
    let e2 = classify_response(500, "internal error", &[]).unwrap_err();
    assert_eq!(exit_code_of(&e2), 1);
}

#[test]
fn success_response_returns_value_and_not_business_error() {
    let v = classify_response(200, r#"{"code":0,"success":true,"data":{"comment_id":"abc"}}"#, &[]).unwrap();
    assert_eq!(v["data"]["comment_id"], "abc");
    // 平台有些老接口只有 code:0 不带 success 字段
    let v2 = classify_response(200, r#"{"code":0,"data":{}}"#, &[]).unwrap();
    assert!(v2.get("data").is_some());
}
