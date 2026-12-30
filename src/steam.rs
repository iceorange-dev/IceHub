//! Steam store catalogue: search, featured games, names, and cover addresses.

use std::{
    collections::{HashMap, HashSet},
    fmt,
    num::ParseIntError,
    str::FromStr,
};

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::net;

const MAX_RESULTS: usize = 30;
const BATCH: usize = 100;
/// Without these, Steam silently omits mature games from search results.
const AGE_COOKIES: &str =
    "birthtime=631152000; lastagecheckage=1-January-1980; mature_content=1; wants_mature_content=1";

/// An application or depot number; Steam draws both from the same space.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct AppId(pub u32);

impl fmt::Display for AppId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

impl FromStr for AppId {
    type Err = ParseIntError;

    fn from_str(text: &str) -> Result<Self, ParseIntError> {
        text.parse().map(Self)
    }
}

#[derive(Clone)]
pub struct Game {
    pub id: AppId,
    pub name: String,
    pub cover: Option<String>,
}

#[derive(Deserialize)]
struct SearchPage {
    items: Vec<SearchItem>,
}

/// The search page identifies a game only through its logo URL.
#[derive(Deserialize)]
struct SearchItem {
    logo: String,
}

#[derive(Deserialize)]
struct Featured {
    top_sellers: Section,
    new_releases: Section,
    specials: Section,
}

#[derive(Deserialize)]
struct Section {
    items: Vec<FeaturedItem>,
}

#[derive(Deserialize)]
struct FeaturedItem {
    id: AppId,
}

#[derive(Deserialize)]
struct Envelope {
    response: Items,
}

#[derive(Deserialize)]
struct Items {
    #[serde(default)]
    store_items: Vec<Item>,
}

#[derive(Deserialize)]
struct Item {
    id: AppId,
    name: Option<String>,
    assets: Option<Assets>,
}

#[derive(Deserialize)]
struct Assets {
    asset_url_format: String,
    header: Option<String>,
}

/// Finds games by name, or exactly one game when the query is an `AppID`.
pub fn search(query: &str) -> Result<Vec<Game>> {
    if let Ok(id) = query.parse() {
        return describe(&[id]);
    }
    let request = net::get("https://store.steampowered.com/search/results/")
        .header("Cookie", AGE_COOKIES)
        .query("term", query)
        // Steam matches titles only in this language and English.
        .query("l", "tchinese")
        .query("category1", "998,994")
        .query("ndl", "1")
        .query("json", "1");
    let page: SearchPage = net::json(request)?;
    describe(&first_unique(page.items.iter().filter_map(|item| app_in_url(&item.logo))))
}

pub fn featured() -> Result<Vec<Game>> {
    let request = net::get("https://store.steampowered.com/api/featuredcategories").query("cc", "tw");
    let page: Featured = net::json(request)?;
    let sections = [page.top_sellers, page.new_releases, page.specials];
    describe(&first_unique(sections.into_iter().flat_map(|section| section.items).map(|item| item.id)))
}

/// Looks up names and covers, keeping the order of `ids`.
///
/// Games Steam no longer lists still get an entry, because they can still be installed.
pub fn describe(ids: &[AppId]) -> Result<Vec<Game>> {
    let mut items = HashMap::new();
    for batch in ids.chunks(BATCH) {
        let input = json!({
            "ids": batch.iter().map(|id| json!({ "appid": id })).collect::<Vec<_>>(),
            "context": { "language": "tchinese", "country_code": "TW" },
            "data_request": { "include_assets": true },
        });
        let request = net::get("https://api.steampowered.com/IStoreBrowseService/GetItems/v1/")
            .query("input_json", input.to_string());
        let page: Envelope = net::json(request)?;
        items.extend(page.response.store_items.into_iter().map(|item| (item.id, item)));
    }
    Ok(ids.iter().map(|&id| game(id, items.remove(&id))).collect())
}

fn game(id: AppId, item: Option<Item>) -> Game {
    let (name, assets) = item.map_or((None, None), |item| (item.name, item.assets));
    let cover = assets.and_then(|assets| {
        let path = assets.asset_url_format.replace("${FILENAME}", &assets.header?);
        Some(format!("https://shared.fastly.steamstatic.com/store_item_assets/{path}"))
    });
    let name = name.filter(|name| !name.is_empty()).unwrap_or_else(|| format!("AppID {id}"));
    Game { id, name, cover }
}

fn app_in_url(url: &str) -> Option<AppId> {
    let (_, rest) = url.split_once("/apps/")?;
    rest.split('/').next()?.parse().ok()
}

fn first_unique(ids: impl Iterator<Item = AppId>) -> Vec<AppId> {
    let mut seen = HashSet::new();
    ids.filter(|&id| seen.insert(id)).take(MAX_RESULTS).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_id_comes_from_the_logo_path() {
        let url = "https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/620/bd23/capsule_sm_120.jpg?t=1";
        assert_eq!(app_in_url(url), Some(AppId(620)));
        assert_eq!(app_in_url("https://shared.fastly.steamstatic.com/steam/bundles/7/x.jpg"), None);
    }

    #[test]
    #[ignore = "uses the network; run with `cargo test -- --ignored`"]
    fn games_are_found_by_their_chinese_title() {
        let games = search("星光咖啡館與死神之蝶").unwrap();
        assert!(games.iter().any(|game| game.id == AppId(1_829_980)));
    }

    #[test]
    fn a_delisted_game_is_still_installable() {
        let unlisted = |name| Some(Item { id: AppId(7), name, assets: None });
        for item in [None, unlisted(None), unlisted(Some(String::new()))] {
            let game = game(AppId(7), item);
            assert_eq!((game.name.as_str(), game.cover), ("AppID 7", None));
        }
    }

    #[test]
    fn results_are_unique_ordered_and_capped() {
        let ids = first_unique([3, 1, 3, 2].into_iter().chain(10..100).map(AppId));
        assert_eq!(ids.len(), MAX_RESULTS);
        assert_eq!(ids[..3], [AppId(3), AppId(1), AppId(2)]);
    }
}
