use xhs_search_rs::api::{
    int_to_base36, map_comments, map_note, map_search_items, num, parse_note_url, urlencode,
    uuid_v4,
};

#[test]
fn num_extracts_digits_like_bridge() {
    assert_eq!(num(&serde_json::json!("85")), 85);
    assert_eq!(num(&serde_json::json!("1.2万")), 12);
    assert_eq!(num(&serde_json::json!("3,456")), 3456);
    assert_eq!(num(&serde_json::json!(85)), 85);
    assert_eq!(num(&serde_json::json!(null)), 0);
    assert_eq!(num(&serde_json::json!("")), 0);
    assert_eq!(num(&serde_json::json!("abc")), 0);
}

#[test]
fn map_search_items_two_rows() {
    let raw = r#"{
        "success": true,
        "code": 0,
        "data": {
            "has_more": true,
            "items": [
                {
                    "id": "note1",
                    "xsec_token": "tok1",
                    "note_card": {
                        "type": "normal",
                        "display_title": "  标题一  ",
                        "user": {"nickname": "作者甲"},
                        "interact_info": {
                            "liked_count": "1.2万",
                            "collected_count": "345",
                            "comment_count": "12"
                        },
                        "image_list": [{"url": "a"}, {"url": "b"}, {"url": "c"}]
                    }
                },
                {
                    "id": "note2",
                    "xsec_token": "tok2",
                    "note_card": {
                        "type": "video",
                        "display_title": "标题二",
                        "user": {"nickname": "作者乙"},
                        "interact_info": {
                            "liked_count": "85",
                            "collected_count": "7",
                            "comment_count": "0"
                        },
                        "image_list": []
                    }
                }
            ]
        }
    }"#;
    let v: serde_json::Value = serde_json::from_str(raw).unwrap();
    let rows = map_search_items(&v);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].id, "note1");
    assert_eq!(rows[0].share, "tok1");
    assert_eq!(rows[0].title, "标题一");
    assert_eq!(rows[0].user, "作者甲");
    assert_eq!(rows[0].r#type, "normal");
    assert_eq!(rows[0].liked, 12);
    assert_eq!(rows[0].collected, 345);
    assert_eq!(rows[0].comments, 12);
    assert_eq!(rows[0].images, 3);
    assert_eq!(rows[1].id, "note2");
    assert_eq!(rows[1].share, "tok2");
    assert_eq!(rows[1].title, "标题二");
    assert_eq!(rows[1].user, "作者乙");
    assert_eq!(rows[1].r#type, "video");
    assert_eq!(rows[1].liked, 85);
    assert_eq!(rows[1].collected, 7);
    assert_eq!(rows[1].comments, 0);
    assert_eq!(rows[1].images, 0);

    // 键序与 xhs-bridge.py 输出一致。
    let s = serde_json::to_string(&rows[0]).unwrap();
    assert_eq!(
        s,
        r#"{"id":"note1","share":"tok1","title":"标题一","user":"作者甲","type":"normal","liked":12,"collected":345,"comments":12,"images":3}"#
    );
}

#[test]
fn map_search_items_missing_fields_default() {
    let v = serde_json::json!({
        "success": true,
        "data": {"items": [{"id": "note3"}]}
    });
    let rows = map_search_items(&v);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, "note3");
    assert_eq!(rows[0].share, "");
    assert_eq!(rows[0].title, "");
    assert_eq!(rows[0].user, "");
    assert_eq!(rows[0].r#type, "");
    assert_eq!(rows[0].liked, 0);
    assert_eq!(rows[0].collected, 0);
    assert_eq!(rows[0].comments, 0);
    assert_eq!(rows[0].images, 0);
    assert!(map_search_items(&serde_json::json!({"success": true, "data": {}})).is_empty());
}

#[test]
fn map_note_with_empty_image_list() {
    let raw = r#"{
        "success": true,
        "data": {
            "items": [
                {
                    "id": "note1",
                    "note_card": {
                        "title": " 详情标题 ",
                        "desc": " 描述 ",
                        "type": "normal",
                        "user": {"nickname": "作者甲"},
                        "ip_location": "广东",
                        "interact_info": {
                            "liked_count": "100",
                            "collected_count": "20",
                            "comment_count": "3"
                        },
                        "image_list": []
                    }
                }
            ]
        }
    }"#;
    let v: serde_json::Value = serde_json::from_str(raw).unwrap();
    let note = map_note(&v).expect("note");
    assert_eq!(note.title, "详情标题");
    assert_eq!(note.desc, "描述");
    assert_eq!(note.user, "作者甲");
    assert_eq!(note.ip, "广东");
    assert_eq!(note.r#type, "normal");
    assert_eq!(note.liked, 100);
    assert_eq!(note.collected, 20);
    assert_eq!(note.comments, 3);
    assert!(note.images.is_empty());
    assert_eq!(
        serde_json::to_string(&note).unwrap(),
        r#"{"title":"详情标题","desc":"描述","user":"作者甲","ip":"广东","type":"normal","liked":100,"collected":20,"comments":3,"images":[]}"#
    );
}

#[test]
fn map_note_image_url_fallbacks_and_empty() {
    let v = serde_json::json!({
        "success": true,
        "data": {"items": [{
            "note_card": {
                "title": "t",
                "image_list": [
                    {"url_default": "u1"},
                    {"urlDefault": "u2"},
                    {"url": "u3"},
                    {"url_default": "", "urlDefault": "", "url": ""},
                    {"url_default": null, "url": "u5"}
                ]
            }
        }]}
    });
    let note = map_note(&v).expect("note");
    assert_eq!(note.images, vec!["u1", "u2", "u3", "u5"]);
    // 空 card / 无 items → None
    assert!(map_note(&serde_json::json!({"data": {"items": []}})).is_none());
    assert!(map_note(&serde_json::json!({"data": {"items": [{}]}})).is_none());
    assert!(map_note(&serde_json::json!({"data": {}})).is_none());
}

#[test]
fn map_comments_sorted_desc_stable_with_subs() {
    let raw = r#"{
        "success": true,
        "data": {
            "comments": [
                {
                    "id": "c1",
                    "content": " 第一条评论 ",
                    "like_count": "5",
                    "ip_location": "北京",
                    "user_info": {"nickname": "用户A"},
                    "sub_comments": [
                        {"content": " 子评论一 ", "like_count": "2", "user_info": {"nickname": "用户A1"}},
                        {"content": "子评论二", "like_count": "1.2万", "user_info": {"nickname": "用户A2"}}
                    ]
                },
                {
                    "id": "c2",
                    "content": "高赞评论",
                    "like_count": "1.2万",
                    "ip_location": "上海",
                    "user_info": {"nickname": "用户B"},
                    "sub_comments": []
                },
                {
                    "id": "c3",
                    "content": "并列评论",
                    "like_count": "12",
                    "ip_location": "浙江",
                    "user_info": {"nickname": "用户C"}
                }
            ]
        }
    }"#;
    let v: serde_json::Value = serde_json::from_str(raw).unwrap();
    let comments = map_comments(&v);
    assert_eq!(comments.len(), 3);
    // likes 降序：12、12、5；同 likes 保持原顺序（稳定排序）。
    assert_eq!(comments[0].content, "高赞评论");
    assert_eq!(comments[0].likes, 12);
    assert_eq!(comments[0].ip, "上海");
    assert_eq!(comments[0].user, "用户B");
    assert!(comments[0].sub.is_empty());
    assert_eq!(comments[1].content, "并列评论");
    assert_eq!(comments[1].likes, 12);
    assert_eq!(comments[1].ip, "浙江");
    assert_eq!(comments[1].user, "用户C");
    assert!(comments[1].sub.is_empty());
    assert_eq!(comments[2].content, "第一条评论");
    assert_eq!(comments[2].likes, 5);
    assert_eq!(comments[2].ip, "北京");
    assert_eq!(comments[2].user, "用户A");
    assert_eq!(comments[2].sub.len(), 2);
    assert_eq!(comments[2].sub[0].content, "子评论一");
    assert_eq!(comments[2].sub[0].likes, 2);
    assert_eq!(comments[2].sub[0].user, "用户A1");
    assert_eq!(comments[2].sub[1].content, "子评论二");
    assert_eq!(comments[2].sub[1].likes, 12);
    assert_eq!(comments[2].sub[1].user, "用户A2");
    assert_eq!(
        serde_json::to_string(&comments[0]).unwrap(),
        r#"{"content":"高赞评论","likes":12,"ip":"上海","user":"用户B","sub":[]}"#
    );
    assert_eq!(
        serde_json::to_string(&comments[2].sub[0]).unwrap(),
        r#"{"content":"子评论一","likes":2,"user":"用户A1"}"#
    );
}

#[test]
fn parse_note_url_variants() {
    let u = parse_note_url("https://www.xiaohongshu.com/explore/abc123?xsec_token=tk");
    assert_eq!(u.note_id, "abc123");
    assert_eq!(u.xsec_token, "tk");
    assert_eq!(u.xsec_source, "pc_search");

    let u = parse_note_url(
        "https://www.xiaohongshu.com/explore/abc123?xsec_token=tk&xsec_source=pc_feed",
    );
    assert_eq!(u.note_id, "abc123");
    assert_eq!(u.xsec_token, "tk");
    assert_eq!(u.xsec_source, "pc_feed");

    let u = parse_note_url("https://www.xiaohongshu.com/explore/abc123");
    assert_eq!(u.note_id, "abc123");
    assert_eq!(u.xsec_token, "");
    assert_eq!(u.xsec_source, "pc_search");

    let u = parse_note_url("https://www.xiaohongshu.com/explore/abc123/?xsec_token=tk");
    assert_eq!(u.note_id, "abc123");
    assert_eq!(u.xsec_token, "tk");

    let u = parse_note_url(
        "https://www.xiaohongshu.com/discovery/item/xyz?xsec_source=pc_search&xsec_token=a%3Db",
    );
    assert_eq!(u.note_id, "xyz");
    assert_eq!(u.xsec_token, "a=b");
}

#[test]
fn int_to_base36_values() {
    assert_eq!(int_to_base36(0), "0");
    assert_eq!(int_to_base36(35), "z");
    assert_eq!(int_to_base36(36), "10");
    assert_eq!(int_to_base36(1295), "zz");
    assert_eq!(int_to_base36(1296), "100");
}

#[test]
fn urlencode_keeps_empty_values_and_doseq_order() {
    let q = urlencode(&[
        ("note_id", "abc"),
        ("cursor", ""),
        ("top_comment_id", ""),
        ("image_formats", "jpg,webp,avif"),
        ("xsec_token", "tk="),
    ]);
    assert_eq!(
        q,
        "note_id=abc&cursor=&top_comment_id=&image_formats=jpg%2Cwebp%2Cavif&xsec_token=tk%3D"
    );
}

#[test]
fn uuid_v4_shape() {
    let u = uuid_v4();
    assert_eq!(u.len(), 36);
    let b = u.as_bytes();
    assert_eq!(b[8], b'-');
    assert_eq!(b[13], b'-');
    assert_eq!(b[18], b'-');
    assert_eq!(b[23], b'-');
    assert_eq!(b[14], b'4');
    assert!(matches!(b[19], b'8' | b'9' | b'a' | b'b'));
}
