use xhs_cli::creator::risk_warning;
use xhs_cli::error::{ErrorKind, classify_response, exit_code_of};

#[test]
fn bootstrap_461_classified_via_api_error_gives_exit_5() {
    let e = classify_response(461, "{}", &[]).unwrap_err();
    assert_eq!(e.kind, ErrorKind::RiskBlocked);
    assert_eq!(exit_code_of(&e), 5);
}

#[test]
fn marketing_diversion_warning_flags_wechat_and_phone_but_not_normal() {
    assert!(risk_warning("有兴趣加我微信 wx12345 详聊").is_some());
    assert!(risk_warning("电话 13812345678").is_some());
    assert!(risk_warning("扫码加群领福利").is_some());
    assert!(risk_warning("这个方法真的很有用，谢谢分享").is_none());
}
