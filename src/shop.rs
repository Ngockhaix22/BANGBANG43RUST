//! Phase 3 Shop catalog loader backed by `fixtures/bangbang_ref/server/normal_shop_catalog.json`.

use crate::fixtures::load_json;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShopPayment {
    #[serde(default)]
    pub key: String,
    #[serde(rename = "coinType", default)]
    pub coin_type: u8, // 1 = cash (xu), 2 = silver (bạc), 3 = golden (xu khóa)
    #[serde(default)]
    pub price: i64,
    #[serde(default = "default_qty")]
    pub quantity: i32,
}

fn default_qty() -> i32 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShopOffer {
    #[serde(rename = "goodsId")]
    pub goods_id: u64,
    #[serde(rename = "itemId", default)]
    pub item_id: u64,
    #[serde(default)]
    pub tab: u32,
    #[serde(rename = "grantKind", default)]
    pub grant_kind: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(rename = "containerType", default)]
    pub container_type: u32,
    #[serde(rename = "maxCount", default = "default_max_count")]
    pub max_count: i32,
    #[serde(default)]
    pub payments: Vec<ShopPayment>,
    #[serde(default = "default_true")]
    pub available: bool,
}

fn default_max_count() -> i32 {
    999
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone)]
pub struct ShopCatalog {
    pub revision: String,
    pub raw_tabs: Vec<serde_json::Value>,
    pub raw_offers: Vec<serde_json::Value>,
    pub raw_boxes: serde_json::Map<String, serde_json::Value>,
    pub offers: Vec<ShopOffer>,
    pub by_goods_id: HashMap<u64, usize>,
}

impl ShopCatalog {
    fn offer_visible_to_client(offer: &ShopOffer) -> bool {
        offer.available
            && (offer.grant_kind != "tank" || crate::engine::kits::is_ported(offer.item_id as i64))
    }

    pub fn shared() -> Arc<Self> {
        static CACHE: OnceLock<Arc<ShopCatalog>> = OnceLock::new();
        Arc::clone(CACHE.get_or_init(|| Arc::new(Self::load_default())))
    }

    pub fn load_default() -> Self {
        let mut raw_tabs = Vec::new();
        let mut raw_offers = Vec::new();
        let mut raw_boxes = serde_json::Map::new();
        let mut offers = Vec::new();
        let mut by_goods_id = HashMap::new();
        let mut hasher = Sha256::new();

        if let Some(json) = load_json("server/normal_shop_catalog.json") {
            hasher.update(json.to_string().as_bytes());
            if let Some(tabs) = json.get("tabs").and_then(|v| v.as_array()) {
                raw_tabs = tabs.clone();
            }
            if let Some(boxes) = json.get("boxes").and_then(|v| v.as_object()) {
                raw_boxes = boxes.clone();
            }
            if let Some(arr) = json.get("offers").and_then(|v| v.as_array()) {
                for item in arr {
                    if let Ok(offer) = serde_json::from_value::<ShopOffer>(item.clone()) {
                        let idx = offers.len();
                        by_goods_id.insert(offer.goods_id, idx);
                        offers.push(offer);
                        raw_offers.push(item.clone());
                    }
                }
            }
        } else {
            hasher.update(b"bangbang-rust-fallback-shop");
        }
        let revision = format!("{:x}", hasher.finalize());

        // Safe fallback offer if fixture file is missing
        if offers.is_empty() {
            let fallback = ShopOffer {
                goods_id: 999200001,
                item_id: 8000006,
                tab: 5,
                grant_kind: "item".to_string(),
                name: "Vé Quét Phó Bản".to_string(),
                description: "Vật phẩm quét nhanh Phó Bản PvE.".to_string(),
                container_type: 2,
                max_count: 999,
                payments: vec![
                    ShopPayment {
                        key: "primary".to_string(),
                        coin_type: 1,
                        price: 20,
                        quantity: 1,
                    },
                    ShopPayment {
                        key: "alternate".to_string(),
                        coin_type: 2,
                        price: 5000,
                        quantity: 1,
                    },
                ],
                available: true,
            };
            by_goods_id.insert(fallback.goods_id, 0);
            offers.push(fallback);
        }

        Self {
            revision,
            raw_tabs,
            raw_offers,
            raw_boxes,
            offers,
            by_goods_id,
        }
    }

    /// Exact schema validated by `m81345_shop_ui.js::validateNormalShopCatalog` for `/capi/normalshopquery.php`.
    pub fn public_catalog_json(&self) -> serde_json::Value {
        let visible: Vec<serde_json::Value> = self
            .raw_offers
            .iter()
            .filter(|raw| {
                let Some(goods_id) = raw.get("goodsId").and_then(|v| v.as_u64()) else {
                    return false;
                };
                self.get_offer(goods_id)
                    .is_some_and(Self::offer_visible_to_client)
            })
            .cloned()
            .collect();
        serde_json::json!({
            "v": 1,
            "revision": self.revision,
            "tabs": self.raw_tabs,
            "offers": visible,
            "boxes": self.raw_boxes,
        })
    }

    pub fn get_offer(&self, goods_id: u64) -> Option<&ShopOffer> {
        self.by_goods_id
            .get(&goods_id)
            .and_then(|&idx| self.offers.get(idx))
    }

    /// Queries shop offers for `/capi/normalshopquery.php` or `/goodsshopquery.php`.
    pub fn query_json(&self, tab: Option<u32>, page: usize, limit: usize) -> serde_json::Value {
        let filtered: Vec<&ShopOffer> = self
            .offers
            .iter()
            .filter(|o| {
                Self::offer_visible_to_client(o)
                    && tab.map(|t| t == 0 || o.tab == t).unwrap_or(true)
            })
            .collect();
        let total = filtered.len();
        let per_page = limit.clamp(1, 100);
        let page_idx = page.saturating_sub(1);
        let start = (page_idx * per_page).min(total);
        let end = (start + per_page).min(total);
        let rows: Vec<serde_json::Value> = filtered[start..end]
            .iter()
            .map(|o| {
                let first_pay = o.payments.first();
                serde_json::json!({
                    "goodsId": o.goods_id,
                    "itemId": o.item_id,
                    "tab": o.tab,
                    "grantKind": o.grant_kind,
                    "name": o.name,
                    "description": o.description,
                    "containerType": o.container_type,
                    "maxCount": o.max_count,
                    "coinType": first_pay.map(|p| p.coin_type).unwrap_or(1),
                    "price": first_pay.map(|p| p.price).unwrap_or(0),
                    "payments": o.payments,
                    "available": o.available
                })
            })
            .collect();

        serde_json::json!({
            "success": true,
            "amount": total,
            "page": page.max(1),
            "limit": per_page,
            "tabs": self.raw_tabs,
            "rows": rows
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_real_normal_shop_catalog_offers() {
        let cat = ShopCatalog::shared();
        assert!(cat.offers.len() >= 100, "expected real shop catalog offers");
        let offer = cat.get_offer(999200001).expect("sample offer 999200001");
        assert_eq!(offer.item_id, 8000006);
        let q = cat.query_json(None, 1, 20);
        assert_eq!(q["success"], true);
        assert_eq!(q["rows"].as_array().unwrap().len(), 20);
    }

    #[test]
    fn client_catalog_hides_unported_tank_offers() {
        let cat = ShopCatalog::shared();
        let hidden = cat
            .offers
            .iter()
            .find(|o| {
                o.available
                    && o.grant_kind == "tank"
                    && !crate::engine::kits::is_ported(o.item_id as i64)
            })
            .expect("fixture should include an unported tank offer");
        let goods_id = hidden.goods_id;

        let public = cat.public_catalog_json();
        assert!(!public["offers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|o| { o.get("goodsId").and_then(|v| v.as_u64()) == Some(goods_id) }));

        let page_count = cat.offers.len().div_ceil(100);
        for page in 1..=page_count {
            let result = cat.query_json(None, page, 100);
            assert!(!result["rows"]
                .as_array()
                .unwrap()
                .iter()
                .any(|o| { o.get("goodsId").and_then(|v| v.as_u64()) == Some(goods_id) }));
        }
    }
}
