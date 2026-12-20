use indexmap::IndexMap;
use serde_json::Value;
use xhs_search_rs::sign::b1::{B1Options, format_telemetry, generate_b1};
use xhs_search_rs::sign::state::{b1_reference, b1_reference_named};
use xhs_search_rs::sign::xs::ALPHABET_XS;

fn golden() -> Value {
    serde_json::from_str(include_str!("fixtures/b1_golden.json")).unwrap()
}

fn b64_decode(s: &str) -> Vec<u8> {
    let mut rev = [0u8; 256];
    for (i, &c) in ALPHABET_XS.iter().enumerate() {
        rev[c as usize] = i as u8;
    }
    let bytes = s.as_bytes();
    let mut out = Vec::new();
    for chunk in bytes.chunks(4) {
        let a = rev[chunk[0] as usize] as u32;
        let b = rev[chunk[1] as usize] as u32;
        let c = if chunk[2] == b'=' {
            0
        } else {
            rev[chunk[2] as usize] as u32
        };
        let d = if chunk[3] == b'=' {
            0
        } else {
            rev[chunk[3] as usize] as u32
        };
        out.push(((a << 2) | (b >> 4)) as u8);
        if chunk[2] != b'=' {
            out.push((((b & 0x0f) << 4) | (c >> 2)) as u8);
        }
        if chunk[3] != b'=' {
            out.push((((c & 0x03) << 6) | d) as u8);
        }
    }
    out
}

fn rc4_utf8_decode(encrypted: &str) -> String {
    let key = b"xhswebmplfbt";
    let mut state: Vec<u8> = (0..=255u8).collect();
    let mut j = 0usize;
    for i in 0..256 {
        j = (j + state[i] as usize + key[i % key.len()] as usize) & 0xff;
        state.swap(i, j);
    }
    let mut i = 0usize;
    let mut j = 0usize;
    let mut units: Vec<u16> = Vec::new();
    for ch in encrypted.encode_utf16() {
        i = (i + 1) & 0xff;
        j = (j + state[i] as usize) & 0xff;
        state.swap(i, j);
        let k = state[(state[i] as usize + state[j] as usize) & 0xff];
        units.push(ch ^ k as u16);
    }
    String::from_utf16(&units).unwrap()
}

fn decode_b1(b1: &str) -> String {
    let bytes = b64_decode(b1);
    let encrypted = String::from_utf8(bytes).unwrap();
    rc4_utf8_decode(&encrypted)
}

fn map_from(v: &Value) -> IndexMap<String, i64> {
    v.as_object()
        .unwrap()
        .iter()
        .map(|(k, val)| (k.clone(), val.as_i64().unwrap()))
        .collect()
}

#[test]
fn b1_reference_matches_python_golden() {
    let g = golden();
    let fx = &g["options"];
    let mut opts = b1_reference(1735000000100);
    assert_eq!(opts.frame_count, fx["x36"].as_u64().map(|_| 2).unwrap_or(2));
    assert_eq!(opts.frame_count, 2);
    assert_eq!(opts.x39, fx["x39"].as_u64().unwrap() as u32);
    assert_eq!(opts.x50, fx["x50"].as_str().unwrap());
    assert_eq!(opts.sec_canvas, fx["secCanvas"].as_str().unwrap());
    assert_eq!(
        opts.telemetry_profile,
        fx["telemetry"]["profile"].as_str().unwrap()
    );
    assert_eq!(
        opts.time_origin,
        fx["telemetry"]["timeOrigin"].as_f64().unwrap()
    );
    assert_eq!(opts.time_origin, 1734999998072.2);
    let keys: Vec<&str> = fx["windowKeys"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert_eq!(opts.window_keys, keys);
    assert_eq!(opts.mouse, map_from(&fx["telemetry"]["mouse"]));
    assert_eq!(opts.keyboard, map_from(&fx["telemetry"]["keyboard"]));
    assert_eq!(opts.page, map_from(&fx["telemetry"]["page"]));
    assert_eq!(opts.state, map_from(&fx["telemetry"]["state"]));
    assert_eq!(opts.features, fx["telemetry"]["features"]);
    let fx_over: IndexMap<String, String> = fx["overrides"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, v)| (k.clone(), v.as_str().unwrap().to_string()))
        .collect();
    assert_eq!(opts.overrides, fx_over);
    assert_eq!(opts.overrides.len(), 1);
    opts.now = fx["now"].as_u64().unwrap();
    let b1 = generate_b1(&opts);
    assert_eq!(b1, g["b1"].as_str().unwrap());
    assert_eq!(b1.len(), 1892);
    assert!(b1.starts_with("I38rHdgs"));
    assert!(b1.len() % 4 == 0 && b1.len() >= 500);
}

#[test]
fn b1_mini_fields_order_and_overrides() {
    let mut opts = b1_reference(1735000000100);
    opts.now = 1735000000200;
    let plain = decode_b1(&generate_b1(&opts));
    assert!(
        plain
            .starts_with("{\"x33\":\"0\",\"x34\":\"0\",\"x35\":\"0\",\"x36\":\"2\",\"x37\":\"0|0|")
    );
    let keys = [
        "x33", "x34", "x35", "x36", "x37", "x38", "x39", "x42", "x43", "x44", "x45", "x46", "x48",
        "x49", "x50", "x51", "x52", "x82", "x84",
    ];
    let mut last = 0usize;
    for k in keys {
        let pos = plain.find(&format!("\"{}\":", k)).unwrap();
        assert!(pos >= last, "key out of order: {}", k);
        last = pos;
    }
    let v: Value = serde_json::from_str(&plain).unwrap();
    assert_eq!(v.as_object().unwrap().len(), 19);
    assert_eq!(v["x44"], "1735000000200");
    assert_eq!(v["x45"], "__SEC_CAV__1-1-1-1-1|");
    assert_eq!(v["x46"], "false");
    assert_eq!(v["x49"], "{list:[],type:}");
    assert_eq!(v["x50"], "131,88,103");
    assert_eq!(
        v["x84"],
        "{mt:{to:1734999998072.2},m:{me:50,mm:50,md:3,mu:3,c:3,dc:1},k:{},p:{ulr:5,ps:1,f:20,b:19,vc:2,rs:1,sc:1},st:{h:0,f:1,kr:0},ft:{ae:2.8905690597867015,ak:5.664426623996462,cdr:0.15566784512304102,bf:{ar:0.9785478547854786,fr:6.242728437964205},fi:3363}}"
    );
    // Object.assign 语义：已知键被覆盖，未知键被 orderedMiniFields 丢弃
    opts.overrides.insert("x84".into(), "OVERRIDE".into());
    opts.overrides.insert("x99".into(), "ignored".into());
    let v2: Value = serde_json::from_str(&decode_b1(&generate_b1(&opts))).unwrap();
    assert_eq!(v2["x84"], "OVERRIDE");
    assert!(v2.get("x99").is_none());
}

#[test]
fn b1_login_profile_template_golden() {
    let g = golden();
    let login = &g["login"];
    let mut opts = b1_reference_named(1735000000100, "login").unwrap();
    opts.now = login["options"]["now"].as_u64().unwrap();
    assert_eq!(opts.telemetry_profile, "login");
    assert_eq!(opts.x39, 0);
    assert_eq!(opts.x50, "");
    assert_eq!(opts.sec_canvas, "__SEC_CAV__1-1-1-1-1|__SEC_UD__|");
    assert_eq!(opts.time_origin, 1734999999308.1);
    assert_eq!(
        opts.overrides.get("x84").map(String::as_str),
        Some(
            "{mt:{to:1734999999308.1},m:{},k:{},p:{ulr:0,rs:1,ps:1,f:1},st:{h:0,f:1,kr:0},ft:{ae:null,ak:null,cdr:null,bf:null,fi:null}}"
        )
    );
    let b1 = generate_b1(&opts);
    assert_eq!(b1, login["b1"].as_str().unwrap());
    assert_eq!(b1.len(), 1628);
    assert!(b1_reference_named(1735000000100, "nope").is_err());
}

fn opts_for(profile: &str, time_origin: f64) -> B1Options {
    let mut o = b1_reference(1735000000100);
    o.now = 1735000000200;
    o.telemetry_profile = profile.into();
    o.time_origin = time_origin;
    o.mouse.clear();
    o.keyboard.clear();
    o.page.clear();
    o.state.clear();
    o.features = serde_json::json!({});
    o
}

#[test]
fn format_telemetry_active_defaults_match_js() {
    let o = opts_for("active", 1735000000000.0);
    assert_eq!(
        format_telemetry(&o),
        "{mt:{to:1735000000000},m:{me:50,mm:50,md:1,mu:1,c:1},k:{},p:{ulr:1,ps:1,f:3,b:3,vc:0,rs:1,sc:0},st:{h:0,f:1,kr:0},ft:{ae:3.3656015629507223,ak:6.231183732330187,cdr:0.4096814442007536,bf:{ar:0.6210873146622735,fr:7.158084478545331},fi:2151.1}}"
    );
}

#[test]
fn format_telemetry_inactive_and_overrides_match_js() {
    let o = opts_for("login", 1734999999072.2);
    assert_eq!(
        format_telemetry(&o),
        "{mt:{to:1734999999072.2},m:{},k:{},p:{ulr:2,ps:1},st:{h:0,f:1,kr:0},ft:{ae:null,ak:null,cdr:null,bf:null,fi:null}}"
    );
    let mut o = opts_for("legacy-active", 1735000000000.0);
    o.features = serde_json::json!({"ae": 1.5, "bf": null});
    assert_eq!(
        format_telemetry(&o),
        "{mt:{to:1735000000000},m:{me:50,mm:50,md:1,mu:1,c:1},k:{},p:{ulr:1,ps:1,f:3,b:3,vc:0,rs:1,sc:0},st:{h:0,f:1,kr:0},ft:{ae:1.5,ak:6.231183732330187,cdr:0.4096814442007536,bf:null,fi:2151.1}}"
    );
    let mut o = opts_for("active", 1735000000000.0);
    o.mouse = IndexMap::from([("me".to_string(), 1)]);
    o.page = IndexMap::from([("ulr".to_string(), 9)]);
    o.state = IndexMap::from([("f".to_string(), 2)]);
    o.features = serde_json::json!({"bf": {"ar": 1, "fr": 2}});
    assert_eq!(
        format_telemetry(&o),
        "{mt:{to:1735000000000},m:{me:1,mm:50,md:1,mu:1,c:1},k:{},p:{ulr:9,ps:1,f:3,b:3,vc:0,rs:1,sc:0},st:{h:0,f:2,kr:0},ft:{ae:3.3656015629507223,ak:6.231183732330187,cdr:0.4096814442007536,bf:{ar:1,fr:2},fi:2151.1}}"
    );
}

#[test]
fn b1_window_keys_sliced_to_300_utf16_units() {
    let mut opts = b1_reference(1735000000100);
    opts.now = 1735000000200;
    opts.window_keys = vec!["a".repeat(200), "b".repeat(200)];
    let v: Value = serde_json::from_str(&decode_b1(&generate_b1(&opts))).unwrap();
    let x82 = v["x82"].as_str().unwrap();
    assert_eq!(x82.encode_utf16().count(), 300);
    assert!(x82.starts_with("1|aaa"));
    assert!(x82.ends_with('b'));
}
