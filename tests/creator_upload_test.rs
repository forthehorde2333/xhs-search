use xhs_search::creator::{
    image_size, permit_first, ros_auth_header, ros_signature,
};

#[test]
fn ros_signature_matches_python_golden_vectors() {
    assert_eq!(
        ros_signature("1700000000;1700003600", "UcaTest123", 13975, "ros-upload.xiaohongshu.com"),
        "02f4735d97c2f085a1f1ed39853a43600992174a"
    );
    assert_eq!(
        ros_signature("1780000000;1780003600", "AbC987", 512, "127.0.0.1"),
        "80ea6679d8b6404ca1896ed7b824f022d05b0b99"
    );
    let auth = ros_auth_header("1700000000;1700003600", "02f4735d97c2f085a1f1ed39853a43600992174a");
    assert!(auth.starts_with("q-sign-algorithm=sha1&q-ak=null&q-sign-time=1700000000;1700003600&q-key-time=1700000000;1700003600"));
    assert!(auth.contains("q-signature=02f4735d97c2f085a1f1ed39853a43600992174a"));
}

#[test]
fn image_size_parses_png_jpeg_gif_and_rejects_junk() {
    let mut png = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0x0d, b'I', b'H', b'D', b'R'];
    png.extend_from_slice(&1280u32.to_be_bytes());
    png.extend_from_slice(&960u32.to_be_bytes());
    let (w, h, mime) = image_size(&png).unwrap();
    assert_eq!((w, h), (1280, 960));
    assert_eq!(mime, "image/png");

    let gif = [b'G', b'I', b'F', b'8', b'9', b'a', 0x40, 0x01, 0xf0, 0x00, 0, 0, 0, 0];
    assert_eq!(image_size(&gif).unwrap(), (320, 240, "image/gif"));

    // 最小 JPEG SOF0 段：FF D8 FF C0 00 11 08 01F4(500) 0280(640)
    let jpg = [0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x11, 0x08, 0x01, 0xF4, 0x02, 0x80];
    assert_eq!(image_size(&jpg).unwrap(), (640, 500, "image/jpeg"));

    assert!(image_size(b"not an image").is_none());
}

#[test]
fn permit_first_parses_both_data_shapes() {
    let p1 = serde_json::json!({
        "code": 0,
        "data": {"uploadTempPermits": [{"uploadAddr": "https://ros-upload.xiaohongshu.com", "fileIds": ["spectrum/abc123"], "expireTime": 1780003600, "token": "tok-1"}]}
    });
    let x = permit_first(&p1).unwrap();
    assert_eq!(x.file_id, "abc123");
    assert_eq!(x.upload_host, "ros-upload.xiaohongshu.com");
    assert_eq!(x.expire_time, "1780003600");
    assert_eq!(x.token, "tok-1");

    let p2 = serde_json::json!({
        "data": {"data": {"uploadTempPermits": [{"fileIds": ["spectrum/def"], "expireTime": "1780009999", "token": "tok2"}]}}
    });
    let x2 = permit_first(&p2).unwrap();
    assert_eq!(x2.file_id, "def");
    assert_eq!(x2.upload_host, "ros-upload.xiaohongshu.com");
}

#[test]
fn upload_cli_dry_run_zero_network_and_invalid_file_exit_2() {
    use std::process::Command;
    let tmp = std::env::temp_dir().join(format!("xhs-up-dry-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).ok();
    let mut png = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0x0d, b'I', b'H', b'D', b'R'];
    png.extend_from_slice(&640u32.to_be_bytes());
    png.extend_from_slice(&480u32.to_be_bytes());
    let p = tmp.join("a.png");
    std::fs::write(&p, &png).unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_xhs-search"))
        .arg("upload").arg(&p)
        .env("XHS_EDITH_BASE_URL_OVERRIDE", "http://127.0.0.1:1")
        .output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    let v: serde_json::Value = serde_json::from_str(&String::from_utf8_lossy(&out.stdout)).unwrap();
    assert_eq!(v["dry_run"], true);
    assert_eq!(v["files"][0]["width"], 640);
    assert_eq!(v["files"][0]["height"], 480);

    let bad = tmp.join("bad.bin");
    std::fs::write(&bad, b"junk").unwrap();
    let out2 = Command::new(env!("CARGO_BIN_EXE_xhs-search"))
        .arg("upload").arg(&bad)
        .output().unwrap();
    assert_eq!(out2.status.code(), Some(2));
}
