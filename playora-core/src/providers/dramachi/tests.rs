use crate::providers::dramachi::models::*;

#[test]
fn test_dramachi_search_deserialization_handles_null_data() {
    let raw_json = r#"{
        "data": null,
        "last_page": 1,
        "next_page": 2
    }"#;
    let resp: DramachiSearchResponse =
        serde_json::from_str(raw_json).expect("deserialize empty search");
    assert!(resp.data.is_empty());
}

#[test]
fn test_dramachi_search_deserialization_with_items() {
    let raw_json = r#"{
        "data": [
            {
                "id": "61779",
                "title": "Queen of Tears",
                "thumb": "queenoftearsktv.jpg",
                "year": "2024",
                "content": "drama"
            },
            {
                "id": "40770",
                "title": "Parasite 2019",
                "thumb": "parasite2019h.jpg",
                "year": "2019",
                "content": "movies"
            }
        ],
        "last_page": 1,
        "next_page": 2
    }"#;
    let resp: DramachiSearchResponse = serde_json::from_str(raw_json).expect("deserialize items");
    let items = resp.data;
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].id, "61779");
    assert_eq!(items[1].content.as_deref(), Some("movies"));
}

#[test]
fn test_dramachi_title_details_deserialization() {
    let raw_json = r#"{
        "album": [
            {
                "id": "61779",
                "title": "Queen of Tears",
                "content": "drama",
                "year": "2024",
                "storyline": "A miraculous love story.",
                "genres": "Drama,Family,Romance"
            }
        ],
        "cast": [
            { "name": "Kim Soo-hyun", "role": null },
            { "name": "Kim Ji-won", "role": null }
        ],
        "seasons": {
            "Season 01": {
                "season_name": "Season 01",
                "versions": [
                    { "version_name": "Original", "rip": "Season 01", "server": "zone1" },
                    { "version_name": "Hindi Dub", "rip": "Season 01 HI DUB", "server": "zone1" }
                ]
            }
        }
    }"#;
    let resp: DramachiTitleDetailsResponse =
        serde_json::from_str(raw_json).expect("deserialize details");
    assert!(resp.album.is_some());
    assert_eq!(resp.album.unwrap()[0].title, "Queen of Tears");
    assert_eq!(resp.cast.unwrap().len(), 2);
    let seasons = resp.seasons.expect("seasons present");
    assert!(seasons.contains_key("Season 01"));
}

#[test]
fn test_dramachi_get_file_deserialization() {
    let raw_json = r#"{
        "fileInfo": [
            {
                "title": "Queen of Tears",
                "f_title": "Queen of Tears S01E16",
                "fid": "628750",
                "disk": "4",
                "url": "zone1/K_Drama/Queen_of_Tears/Season_01/ep16.mkv",
                "filename": "ep16.mkv",
                "size": "218.32 MB"
            }
        ],
        "hostInfo": {
            "host": "o4nbr2fc.pdkvzojivp.xyz",
            "isDL": true
        }
    }"#;
    let resp: DramachiFileInfoResponse =
        serde_json::from_str(raw_json).expect("deserialize file info");
    let file = resp
        .file_info
        .expect("file_info")
        .pop()
        .expect("first file");
    assert_eq!(file.fid.as_deref(), Some("628750"));
    assert_eq!(
        resp.host_info.expect("host_info").host,
        "o4nbr2fc.pdkvzojivp.xyz"
    );
}

// Regression (2026-12-15, "The Thorn 2026"): the live title_v2
// response for id 77351 sends `"cast":false` — the API's PHP-style
// "no cast" — and the old model (only `#[serde(default)]`) failed
// the WHOLE parse on that one field, so the detail page showed
// "Details unavailable" with no synopsis and no streams, even though
// Dramachi has all 36 episodes. This payload is the real response
// (fetched live 2026-12-15; the 10-item `related` array is omitted —
// it is ignored by the model — and so are the album's extra unknown
// fields). It must parse, with cast absent and seasons intact.
#[test]
fn test_dramachi_title_details_cast_false_regression_77351() {
    let raw_json = r#"{
        "album": [
            {
                "id": "77351",
                "title": "The Thorn 2026",
                "category": "c drama",
                "content": "drama",
                "year": "2026",
                "storyline": "Li Che and Xie Han are childhood best friends whose lives are torn apart by the persecution of Dong Ge and his criminal associates. Having both lost their families, they make a pact to become police officers together. However, fate takes an unexpected turn, leading the two down completely different paths instead of joining forces to protect the peace of Lankang.",
                "director": "",
                "writers": "",
                "genres": "Mystery, Crime",
                "language": "Chinese",
                "thumb": "6b21327d62ba6.jpg"
            }
        ],
        "cast": false,
        "seasons": {
            "Season 01": {
                "season_name": "Season 01",
                "versions": [
                    {
                        "version_name": "Original",
                        "rip": "Season 01",
                        "server": "zone1",
                        "audio_languages": ["chi"]
                    }
                ]
            }
        },
        "has_multiple_versions": false
    }"#;
    let resp: DramachiTitleDetailsResponse =
        serde_json::from_str(raw_json).expect("cast:false must not fail the parse");
    let album = resp.album.expect("album present");
    assert_eq!(album[0].title, "The Thorn 2026");
    assert!(album[0].storyline.as_deref().is_some_and(|s| s.contains("Li Che")));
    assert!(resp.cast.is_none());
    let seasons = resp.seasons.expect("seasons present");
    let group = seasons.get("Season 01").expect("Season 01 present");
    assert_eq!(
        group.versions.as_ref().expect("versions")[0].rip,
        "Season 01"
    );
}

#[test]
fn test_dramachi_title_details_false_fields_parse_as_absent() {
    let raw_json = r#"{"album": false, "cast": false, "seasons": false}"#;
    let resp: DramachiTitleDetailsResponse =
        serde_json::from_str(raw_json).expect("false fields must parse as absent");
    assert!(resp.album.is_none());
    assert!(resp.cast.is_none());
    assert!(resp.seasons.is_none());
}

#[test]
fn test_dramachi_episode_list_and_file_info_false_parse_as_absent() {
    let ep: DramachiEpisodeListResponse =
        serde_json::from_str(r#"{"episode_list": false}"#).expect("episode_list:false parses");
    assert!(ep.episode_list.is_none());
    let fi: DramachiFileInfoResponse = serde_json::from_str(r#"{"fileInfo": false, "hostInfo": false}"#)
        .expect("fileInfo/hostInfo:false parse");
    assert!(fi.file_info.is_none());
    assert!(fi.host_info.is_none());
}

#[test]
fn test_dramachi_search_false_data_and_numeric_ids() {
    let resp: DramachiSearchResponse = serde_json::from_str(
        r#"{"data": false, "last_page": "3", "next_page": 2}"#,
    )
    .expect("data:false parses");
    assert!(resp.data.is_empty());
    assert_eq!(resp.last_page, Some(3));
    assert_eq!(resp.next_page, Some(2));

    let resp: DramachiSearchResponse = serde_json::from_str(
        r#"{"data": [{"id": 77351, "title": "The Thorn 2026", "year": 2026, "content": "drama"}], "last_page": 1}"#,
    )
    .expect("numeric id/year parse");
    assert_eq!(resp.data.len(), 1);
    assert_eq!(resp.data[0].id, "77351");
    assert_eq!(resp.data[0].year.as_deref(), Some("2026"));
}

#[test]
fn test_dramachi_search_skips_unparseable_item() {
    // One bad item (a bare string, and one with no id) must not kill
    // the page — only the good item survives.
    let resp: DramachiSearchResponse = serde_json::from_str(
        r#"{"data": [{"id": "1", "title": "Good"}, "junk", {"title": "No id"}], "last_page": 1}"#,
    )
    .expect("bad items must not fail the page");
    assert_eq!(resp.data.len(), 1);
    assert_eq!(resp.data[0].title, "Good");
}
