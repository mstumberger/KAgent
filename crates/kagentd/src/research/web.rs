//! The web of a research: the daemon's own search chain and page reading (web.md), so there is one egress guard for all of it.

use std::sync::Arc;

use async_trait::async_trait;
use kagent_core::research::sites::SiteRules;
use kagent_core::research::{Found, Page};

use crate::web::fetch::{Fetched, NoPage};
use crate::web::page_reader::ReaderError;
use crate::web::Fail;

pub struct DaemonWeb(pub Arc<crate::web::Web>);

#[async_trait]
impl kagent_core::research::Web for DaemonWeb {
    async fn search(&self, query: &str) -> Result<Vec<Found>, String> {
        let found = self.0.search_found(query).await.map_err(|e| e.to_string())?;
        Ok(found.hits.into_iter().map(|h| Found { title: h.title, url: h.url }).collect())
    }

    async fn page(&self, url: &str, rules: &SiteRules) -> Result<Page, String> {
        match self.0.read_page(url, false, &|address| rules.allows(address)).await {
            Ok((url, Fetched::Html(page), _)) => Ok(Page { url, title: page.title, text: page.text }),
            Ok((url, Fetched::Text(text), _)) => Ok(Page { url, title: String::new(), text }),
            Err(e) => Err(why(&e)),
        }
    }
}

/// The reason for the report, in KAgent's words: what a server wrote (a type, an address it leads to) stays out of it.
fn why(e: &NoPage) -> String {
    match e {
        NoPage::Challenge | NoPage::Reader(ReaderError::Challenge(_)) => "it asks for a human check".into(),
        NoPage::Plain(Fail::Refused { .. }, _) | NoPage::Reader(ReaderError::Refused { .. }) => "it leads to an address KAgent does not open".into(),
        NoPage::Plain(Fail::TooManyRedirects(_), _) => "too many redirects".into(),
        NoPage::Plain(Fail::NotText { .. }, _) => "it is not a text page".into(),
        NoPage::Plain(Fail::Network(_), _) => "no answer".into(),
        NoPage::Plain(fail @ (Fail::Status(_) | Fail::Timeout | Fail::TooLarge(_) | Fail::Empty | Fail::LeftOut), _) => fail.to_string(),
        NoPage::Reader(fail @ (ReaderError::Status(_) | ReaderError::TooLarge | ReaderError::Timeout)) => fail.to_string(),
        NoPage::Reader(_) => "the reader could not open it".into(),
    }
}
