use std::collections::VecDeque;
use std::fmt;

use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::{Client, Error, Result};

type Query = Vec<(String, String)>;

/// A lazily fetched, paginated list.
///
/// Nothing is requested until you call a method. Use
/// [`next`](Self::next) to walk item by item, [`next_page`](Self::next_page)
/// to get one HTTP response at a time, or [`all`](Self::all) to collect
/// everything. Pages are fetched in order by following Oura's `next_token`;
/// a [datetime series](crate::Series) also walks its 30-day windows in order.
///
/// After an error, calling again retries the same request.
///
/// Do not mix `next_page` with `next`: items that `next` has buffered are
/// only returned by `next` and `all`.
pub struct Pages<T> {
    client: Client,
    path: String,
    /// Base queries still to be paged through, one per window.
    windows: VecDeque<Query>,
    /// The window being paged through, if any.
    current: Option<Query>,
    next_token: Option<String>,
    buffer: VecDeque<T>,
    /// An error detected before any request (such as an invalid path),
    /// returned by the first call.
    pending_error: Option<Error>,
}

/// One response of a paginated list.
#[derive(Debug, Clone)]
pub struct Page<T> {
    items: Vec<T>,
    next_token: Option<String>,
}

impl<T> Page<T> {
    /// The items in this page. May be empty even if more pages follow.
    pub fn items(&self) -> &[T] {
        &self.items
    }

    /// Consumes the page, returning its items.
    pub fn into_items(self) -> Vec<T> {
        self.items
    }

    /// The `next_token` Oura returned with this page, if another page of the
    /// same window follows.
    pub fn next_token(&self) -> Option<&str> {
        self.next_token.as_deref()
    }
}

#[derive(Deserialize)]
struct ListResponse<T> {
    data: Vec<T>,
    next_token: Option<String>,
}

impl<T> Pages<T> {
    pub(crate) fn new(client: Client, path: String, windows: Vec<Query>) -> Self {
        Self {
            client,
            path,
            windows: windows.into(),
            current: None,
            next_token: None,
            buffer: VecDeque::new(),
            pending_error: None,
        }
    }

    pub(crate) fn failed(client: Client, error: Error) -> Self {
        let mut pages = Self::new(client, String::new(), Vec::new());
        pages.pending_error = Some(error);
        pages
    }
}

impl<T: DeserializeOwned> Pages<T> {
    /// Fetches the next page with one HTTP request, or returns `None` when
    /// the list is exhausted.
    pub async fn next_page(&mut self) -> Result<Option<Page<T>>> {
        if let Some(error) = self.pending_error.take() {
            return Err(error);
        }
        let mut query = match &self.current {
            Some(query) => query.clone(),
            None => match self.windows.pop_front() {
                Some(query) => {
                    self.current = Some(query.clone());
                    query
                }
                None => return Ok(None),
            },
        };
        if let Some(token) = &self.next_token {
            query.push(("next_token".to_owned(), token.clone()));
        }
        let response: ListResponse<T> = self.client.get_json(&self.path, &query).await?;
        self.next_token = response.next_token.filter(|token| !token.is_empty());
        if self.next_token.is_none() {
            self.current = None;
        }
        Ok(Some(Page {
            items: response.data,
            next_token: self.next_token.clone(),
        }))
    }

    /// Returns the next item, fetching pages as needed, or `None` when the
    /// list is exhausted.
    pub async fn next(&mut self) -> Result<Option<T>> {
        loop {
            if let Some(item) = self.buffer.pop_front() {
                return Ok(Some(item));
            }
            match self.next_page().await? {
                Some(page) => self.buffer.extend(page.items),
                None => return Ok(None),
            }
        }
    }

    /// Fetches every remaining page and returns all items in order.
    pub async fn all(mut self) -> Result<Vec<T>> {
        let mut items: Vec<T> = self.buffer.drain(..).collect();
        while let Some(page) = self.next_page().await? {
            items.extend(page.items);
        }
        Ok(items)
    }
}

impl<T> fmt::Debug for Pages<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pages")
            .field("path", &self.path)
            .field("remaining_windows", &self.windows.len())
            .field("has_next_token", &self.next_token.is_some())
            .field("buffered", &self.buffer.len())
            .finish_non_exhaustive()
    }
}
