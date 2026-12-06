//! `list`, `get` and `raw`: fetch JSON and print it, numbers spelled as
//! Oura sent them (see [`Json`]).

use std::io::Write;

use ouraring::Client;

use crate::error::CliError;
use crate::json::Json;
use crate::output::{self, Flow};
use crate::plan::{ListPlan, Query};

/// Prints each listed document as a JSON line, flushing after every page so
/// that output streams while later pages are fetched.
pub async fn list(client: &Client, plan: &ListPlan, out: &mut dyn Write) -> Result<(), CliError> {
    match plan {
        ListPlan::Single { path } => {
            let value: Json = client.raw().get_as(path, &[]).await?;
            let _ = output::write_line(out, &value)?;
            let _ = output::flush(out)?;
        }
        ListPlan::Pages { path, requests } => {
            for request in requests {
                let mut pages = client
                    .raw()
                    .list_as::<Json>(path, &borrowed(&request.query));
                while let Some(page) = pages.next_page().await? {
                    for item in page.items().iter().filter(|item| request.keep.keeps(item)) {
                        if output::write_line(out, item)? == Flow::Closed {
                            return Ok(());
                        }
                    }
                    if output::flush(out)? == Flow::Closed {
                        return Ok(());
                    }
                }
            }
        }
    }
    Ok(())
}

/// Prints the JSON at `path`.
pub async fn get(
    client: &Client,
    path: &str,
    query: &Query,
    out: &mut dyn Write,
    pretty: bool,
) -> Result<(), CliError> {
    let value: Json = client.raw().get_as(path, &borrowed(query)).await?;
    let _ = output::write_document(out, &value, pretty)?;
    Ok(())
}

fn borrowed(query: &Query) -> Vec<(&str, &str)> {
    query
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect()
}
