pub mod discord_rpc;
pub mod notifications;
pub mod os_integration;
pub mod theme;
pub mod updater;

pub fn open_site(url: &str) -> anyhow::Result<()> {
    let url = url::Url::parse(url.trim())?;
    anyhow::ensure!(
        matches!(url.scheme(), "https" | "http"),
        "Expected a web URL"
    );
    open::that(url.as_str())?;
    Ok(())
}
