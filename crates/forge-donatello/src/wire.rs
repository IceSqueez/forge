use serde::Deserialize;

#[derive(Deserialize)]
#[serde(untagged)]
pub(crate) enum NumberOrText {
    Number(serde_json::Number),
    Text(String),
}

impl NumberOrText {
    pub(crate) fn as_text(&self) -> String {
        match self {
            Self::Number(number) => number.to_string(),
            Self::Text(text) => text.clone(),
        }
    }

    fn as_count(&self) -> Option<u64> {
        match self {
            Self::Number(number) => number.as_u64(),
            Self::Text(text) => text.trim().parse().ok(),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MeWire {
    #[serde(default)]
    pub(crate) nickname: Option<String>,
    #[serde(default)]
    pub(crate) page: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DonatesPageWire {
    #[serde(default)]
    pub(crate) content: Vec<serde_json::Value>,
    #[serde(default)]
    pages: Option<NumberOrText>,
    #[serde(default)]
    total: Option<NumberOrText>,
    #[serde(default)]
    pub(crate) last: Option<bool>,
}

impl DonatesPageWire {
    pub(crate) fn page_count(&self) -> Option<u64> {
        self.pages.as_ref().and_then(NumberOrText::as_count)
    }

    pub(crate) fn total_count(&self) -> Option<u64> {
        self.total.as_ref().and_then(NumberOrText::as_count)
    }
}

pub(crate) const DONATION_ID_FIELD: &str = "pubId";
pub(crate) const CREATED_AT_FIELD: &str = "createdAt";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DonateWire {
    pub(crate) pub_id: String,
    #[serde(default)]
    pub(crate) client_name: Option<String>,
    #[serde(default)]
    pub(crate) message: Option<String>,
    pub(crate) amount: NumberOrText,
    pub(crate) currency: String,
    #[serde(default)]
    pub(crate) is_published: Option<bool>,
    pub(crate) created_at: String,
}

#[cfg(test)]
mod tests {
    mod page_metadata {
        use rstest::rstest;
        use serde_json::{Value, json};

        use crate::wire::DonatesPageWire;

        #[rstest]
        #[case::number(json!(3), json!(45), (Some(3), Some(45)))]
        #[case::padded_numeric_string(json!("3"), json!(" 45 "), (Some(3), Some(45)))]
        #[case::non_numeric_is_none(json!("many"), json!(-1), (None, None))]
        #[case::null_is_none(json!(null), json!(null), (None, None))]
        fn counts_parse_from_wire_value(
            #[case] pages: Value,
            #[case] total: Value,
            #[case] expected: (Option<u64>, Option<u64>),
        ) {
            let page: DonatesPageWire =
                serde_json::from_value(json!({ "content": [], "pages": pages, "total": total }))
                    .unwrap();

            assert_eq!((page.page_count(), page.total_count()), expected);
        }
    }
}
