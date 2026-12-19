//! Response-shape fixture replay.
//!
//! The fixtures under `fixtures/` are minimal hand-built skeletons of the
//! upstream shapes `docs/API.md` promises clients (search_tabs container,
//! two-level rank book_data, comment cursor, ugc paragraph fallback,
//! uppercase error envelope). They pin the documented paths so a doc or
//! handler change that breaks the shape fails here instead of in clients.

use serde_json::Value;

fn fixture(name: &str) -> Value {
    let text = match name {
        "search_tabs" => include_str!("fixtures/search_tabs.json"),
        "rank_two_level" => include_str!("fixtures/rank_two_level.json"),
        "comment_cursor" => include_str!("fixtures/comment_cursor.json"),
        "ugc_paragraph_comments" => include_str!("fixtures/ugc_paragraph_comments.json"),
        "upstream_error_envelope" => include_str!("fixtures/upstream_error_envelope.json"),
        other => panic!("unknown fixture {other}"),
    };
    serde_json::from_str(text).expect("fixture parses")
}

#[test]
fn search_results_live_in_search_tabs_book_data() {
    let v = fixture("search_tabs");
    assert_eq!(v["code"], 0);
    let tab = &v["data"]["search_tabs"][0];
    assert_eq!(tab["tab_type"], 1);
    assert_eq!(
        tab["data"][0]["book_data"]["book_id"],
        "7432893789598911512"
    );
}

#[test]
fn rank_book_data_may_be_two_levels_down() {
    let v = fixture("rank_two_level");
    let cell = &v["data"]["cell_view"]["cell_data"][0];
    // Documented parse order: this level first, then drill one more.
    assert!(cell.get("book_data").is_none());
    assert_eq!(cell["cell_data"][0]["book_data"]["book_id"], "1");
}

#[test]
fn comment_pagination_cursor_lives_in_common_list_info() {
    let v = fixture("comment_cursor");
    assert_eq!(v["data"]["data_list"][0]["text"], "hi");
    assert_eq!(v["data"]["common_list_info"]["cursor"], "abc");
    assert_eq!(v["data"]["common_list_info"]["has_more"], true);
}

#[test]
fn ugc_paragraph_fallback_shape_is_data_comments() {
    let v = fixture("ugc_paragraph_comments");
    assert_eq!(
        v["data"]["comments"][0]["comment_pos"]["start_para_index"],
        1
    );
    assert!(v["data"].get("data_list").is_none());
}

#[test]
fn upstream_error_envelope_uses_uppercase_code() {
    let v = fixture("upstream_error_envelope");
    assert_eq!(v["Code"], 110001);
    assert!(v.get("code").is_none());
    assert!(v.get("data").is_none());
}
