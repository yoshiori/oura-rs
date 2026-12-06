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
/// The methods can be mixed freely and never skip or repeat an item: if
/// `next` has buffered the rest of a page, `next_page` first returns those
/// buffered items as a page of their own, without an HTTP request.
///
/// A [`Collection`](crate::Collection) or [`Series`](crate::Series) list
/// drops what Oura returns outside the requested range (see
/// [`Collection::list`](crate::Collection::list)) from each response, so a
/// page can be empty although Oura sent documents, and more pages may still
/// follow. [`Raw::list`](crate::Raw::list) yields everything Oura sends.
///
/// ```no_run
/// use ouraring::{Client, jiff::civil::date};
///
/// # async fn run() -> ouraring::Result<()> {
/// let client = Client::sandbox();
/// let november = date(2026, 11, 1)..=date(2026, 11, 30);
///
/// // Item by item:
/// let mut days = client.daily_readiness().list(november.clone());
/// while let Some(day) = days.next().await? {
///     println!("{} {:?}", day.day, day.score);
/// }
///
/// // One response at a time:
/// let mut pages = client.daily_readiness().list(november.clone());
/// while let Some(page) = pages.next_page().await? {
///     println!("{} documents, more: {}", page.items().len(), page.next_token().is_some());
/// }
///
/// // Everything at once:
/// let all = client.daily_readiness().list(november).all().await?;
/// println!("{} documents", all.len());
/// # Ok(()) }
/// ```
///
/// After an HTTP or decoding error, calling again retries the same request.
/// If Oura answers with the same `next_token` that was just sent, the pager
/// returns [`Error::InvalidResponse`] instead of requesting that page forever,
/// and is finished afterwards.
///
/// # Cancellation safety
///
/// [`next_page`](Self::next_page) and [`next`](Self::next) are cancellation
/// safe: the pager changes its state only after a response has arrived and
/// been decoded, so dropping the future (for example in `tokio::select!` or
/// on a timeout) loses and repeats nothing, and the next call requests the
/// same page again. [`all`](Self::all) consumes the pager, so dropping its
/// future discards everything it had collected.
#[must_use = "Pages is lazy and does nothing until next, next_page or all is awaited"]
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
    /// How many windows have been started; the current one is the last.
    started: usize,
    /// Which received items belong to the list, given the index of the
    /// window they came from; the others are dropped before they are
    /// buffered or returned.
    keep: Option<Keep<T>>,
}

type Keep<T> = Box<dyn Fn(&T, usize) -> bool + Send + Sync>;

/// One response of a paginated list.
#[derive(Debug, Clone)]
pub struct Page<T> {
    items: Vec<T>,
    next_token: Option<String>,
}

impl<T> Page<T> {
    /// The items in this page. May be empty even if more pages follow, also
    /// when every item of the response was outside the requested range.
    pub fn items(&self) -> &[T] {
        &self.items
    }

    /// Consumes the page, returning its items.
    pub fn into_items(self) -> Vec<T> {
        self.items
    }

    /// The `next_token` Oura returned with this page, if another page of the
    /// same window follows. Filtering never changes it.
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
            started: 0,
            keep: None,
        }
    }

    /// Yields only the items for which `keep` is true.
    pub(crate) fn filtered(self, keep: impl Fn(&T) -> bool + Send + Sync + 'static) -> Self {
        self.filtered_by_window(move |item, _| keep(item))
    }

    /// Yields only the items for which `keep(item, window)` is true, where
    /// `window` is the index of the query the item's response answered.
    pub(crate) fn filtered_by_window(
        mut self,
        keep: impl Fn(&T, usize) -> bool + Send + Sync + 'static,
    ) -> Self {
        self.keep = Some(Box::new(keep));
        self
    }

    fn finish(&mut self) {
        self.windows.clear();
        self.current = None;
        self.next_token = None;
    }

    pub(crate) fn failed(client: Client, error: Error) -> Self {
        let mut pages = Self::new(client, String::new(), Vec::new());
        pages.pending_error = Some(error);
        pages
    }
}

impl<T: DeserializeOwned> Pages<T> {
    /// Returns the next page, or `None` when the list is exhausted.
    ///
    /// Normally this is one HTTP request. If [`next`](Self::next) has
    /// buffered items, they are returned first as a page without a request;
    /// its [`next_token`](Page::next_token) is the token of the page that
    /// will be requested next, if any.
    ///
    /// Cancellation safe (see [above](Self#cancellation-safety)).
    ///
    /// # Errors
    ///
    /// Any [error of a request](Error#errors-of-a-request); the next call
    /// retries the same request. [`Error::InvalidResponse`] if Oura repeats
    /// the `next_token` it was sent; the pager is finished afterwards. For
    /// [`Raw::list`](crate::Raw::list), the first call returns
    /// [`Error::InvalidArgument`] for an invalid path.
    pub async fn next_page(&mut self) -> Result<Option<Page<T>>> {
        if let Some(error) = self.pending_error.take() {
            return Err(error);
        }
        if !self.buffer.is_empty() {
            return Ok(Some(Page {
                items: self.buffer.drain(..).collect(),
                next_token: self.next_token.clone(),
            }));
        }
        let mut query = match &self.current {
            Some(query) => query.clone(),
            None => match self.windows.pop_front() {
                Some(query) => {
                    self.current = Some(query.clone());
                    self.started += 1;
                    query
                }
                None => return Ok(None),
            },
        };
        if let Some(token) = &self.next_token {
            query.push(("next_token".to_owned(), token.clone()));
        }
        let response: ListResponse<T> = self.client.get_json(&self.path, &query).await?;
        let next_token = response.next_token.filter(|token| !token.is_empty());
        if next_token.is_some() && next_token == self.next_token {
            self.finish();
            return Err(Error::InvalidResponse {
                message: "Oura returned the same pagination token that was just sent, so \
                          paging was stopped to avoid an endless loop; retry later, and \
                          report it if it persists"
                    .to_owned(),
            });
        }
        self.next_token = next_token;
        if self.next_token.is_none() {
            self.current = None;
        }
        let mut items = response.data;
        if let Some(keep) = &self.keep {
            let window = self.started - 1;
            items.retain(|item| keep(item, window));
        }
        Ok(Some(Page {
            items,
            next_token: self.next_token.clone(),
        }))
    }

    /// Returns the next item, fetching pages as needed, or `None` when the
    /// list is exhausted.
    ///
    /// Cancellation safe (see [above](Self#cancellation-safety)).
    ///
    /// # Errors
    ///
    /// As for [`next_page`](Self::next_page).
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
    ///
    /// Not cancellation safe: it consumes the pager, so dropping the future
    /// discards the items collected so far. Loop over
    /// [`next_page`](Self::next_page) to keep them.
    ///
    /// # Errors
    ///
    /// The first error [`next_page`](Self::next_page) returns; the items
    /// collected before it are discarded.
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
