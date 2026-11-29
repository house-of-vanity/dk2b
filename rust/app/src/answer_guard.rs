//! Conservative correction of explicit item-price claims against supplied facts.
use crate::entities::Catalog;
use serde_json::{Value, json};
pub fn prices(
    answer: &str,
    facts: &Value,
    targets: &Value,
    catalog: &Catalog,
) -> (String, Vec<Value>) {
    let targets = targets.as_array().cloned().unwrap_or_default();
    let known: Vec<_> = facts["entities"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| {
            if e["kind"] != "items" {
                return None;
            }
            let id = e["id"].as_str()?;
            let cost = e["definition"]["cost"].as_u64()?;
            targets
                .iter()
                .any(|t| t.as_str() == Some(id))
                .then_some((id, cost))
        })
        .collect();
    let mut result = String::new();
    let mut corrections = Vec::new();
    for clause in answer.split_inclusive(['.', '!', '?', '\n', '。', '！', '？']) {
        let lower = clause.to_lowercase();
        if [
            "продаж",
            "выкуп",
            "компонент",
            "рецепт",
            "sell",
            "refund",
            "recipe",
            "売却",
            "買い戻し",
            "部品",
            "レシピ",
        ]
        .iter()
        .any(|s| lower.contains(s))
        {
            result.push_str(clause);
            continue;
        }
        let mentions = catalog.mentions(clause);
        let items: Vec<_> = mentions
            .iter()
            .filter(|m| m.entity.kind == "items")
            .collect();
        let selected = if items.is_empty() && known.len() == 1 {
            Some(known[0])
        } else if items.iter().all(|m| items[0].entity.name == m.entity.name) {
            known
                .iter()
                .copied()
                .find(|(id, _)| items.first().is_some_and(|m| m.entity.name == *id))
        } else {
            None
        };
        let Some((id, cost)) = selected else {
            result.push_str(clause);
            continue;
        };
        let mut replacement = None;
        let mut iter = clause.char_indices().peekable();
        while let Some((start, c)) = iter.next() {
            if !c.is_ascii_digit() {
                continue;
            }
            let mut end = start + c.len_utf8();
            while let Some(&(i, c)) = iter.peek() {
                if c.is_ascii_digit() || c == ' ' || c == '\u{a0}' || c == ',' {
                    end = i + c.len_utf8();
                    iter.next();
                } else {
                    break;
                }
            }
            let digits = clause[start..end].trim_end();
            let end = start + digits.len();
            let suffix = clause[end..].trim_start().to_lowercase();
            if !suffix.starts_with("золот")
                && !suffix.starts_with("gold")
                && !suffix.starts_with("ゴールド")
            {
                continue;
            }
            let prefix = clause[..start].to_lowercase();
            let explicit = prefix.contains("стоим")
                || prefix.contains("цена")
                || prefix.contains("cost")
                || prefix.contains("price")
                || ["価格", "費用", "値段", "コスト"]
                    .iter()
                    .any(|word| prefix.contains(word))
                || prefix.trim_end().ends_with("стоит")
                || items
                    .last()
                    .is_some_and(|m| m.end <= start && clause[m.end..start].trim() == "(");
            if !explicit {
                break;
            }
            let number = digits.replace([' ', '\u{a0}', ','], "").parse::<u64>().ok();
            if number.is_some_and(|n| n != cost) {
                replacement = Some((start, end, cost.to_string()));
                corrections.push(json!({"entity":id,"claimed":number,"source_cost":cost}));
            }
            break;
        }
        if let Some((a, b, value)) = replacement {
            result.push_str(&clause[..a]);
            result.push_str(&value);
            result.push_str(&clause[b..]);
        } else {
            result.push_str(clause);
        }
    }
    (result, corrections)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn japanese_price_claims_keep_wallet_and_component_amounts() {
        let facts =
            json!({"entities":[{"kind":"items","id":"desolator","definition":{"cost":3500}}]});
        let targets = json!(["desolator"]);
        let (answer, changes) = prices(
            "Desolatorの価格は4975ゴールド。所持金は1456ゴールド。部品の価格は250ゴールド。",
            &facts,
            &targets,
            Catalog::builtin(),
        );
        assert_eq!(
            answer,
            "Desolatorの価格は3500ゴールド。所持金は1456ゴールド。部品の価格は250ゴールド。"
        );
        assert_eq!(changes.len(), 1);
    }
    #[test]
    fn correct_only_explicit_unambiguous_prices_not_player_gold() {
        let f = json!({"entities":[{"kind":"items","id":"desolator","definition":{"cost":3500}}]});
        let t = json!(["desolator"]);
        let c = Catalog::builtin();
        let (s, changes) = prices(
            "Полная стоимость Дезолатора — 4975 золота. Сейчас 1456 золота. Дезолятор (250 золота).",
            &f,
            &t,
            c,
        );
        assert_eq!(
            s,
            "Полная стоимость Дезолатора — 3500 золота. Сейчас 1456 золота. Дезолятор (3500 золота)."
        );
        assert_eq!(changes.len(), 2);
        assert_eq!(
            prices("Дезолятор при 1456 золота", &f, &t, c).0,
            "Дезолятор при 1456 золота"
        );
    }
}
