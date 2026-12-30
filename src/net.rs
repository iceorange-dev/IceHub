//! The only network client: one agent, one size limit, one timeout.

use std::{sync::LazyLock, time::Duration};

use anyhow::Result;
use serde::de::DeserializeOwned;
use ureq::{
    Agent, Proxy, RequestBuilder,
    tls::{RootCerts, TlsConfig, TlsProvider},
    typestate::WithoutBody,
};
use windows_registry::CURRENT_USER;

const MAX_BODY: u64 = 256 * 1024 * 1024;

static AGENT: LazyLock<Agent> = LazyLock::new(|| {
    // The bundled roots do not cover every host; Windows' certificate store does.
    let tls = TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build();
    Agent::config_builder()
        .tls_config(tls)
        .proxy(Proxy::try_from_env().or_else(system_proxy))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
        .timeout_global(Some(Duration::from_mins(2)))
        .build()
        .new_agent()
});

/// The proxy configured in Windows' Internet settings, if it is switched on.
fn system_proxy() -> Option<Proxy> {
    let settings = CURRENT_USER.open(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings").ok()?;
    let enabled = settings.get_u32("ProxyEnable").ok()? == 1;
    let server = settings.get_string("ProxyServer").ok()?;
    Proxy::new(&server).ok().filter(|_| enabled)
}

pub fn get(url: &str) -> RequestBuilder<WithoutBody> {
    AGENT.get(url)
}

pub fn bytes(request: RequestBuilder<WithoutBody>) -> Result<Vec<u8>> {
    Ok(request.call()?.body_mut().with_config().limit(MAX_BODY).read_to_vec()?)
}

pub fn json<T: DeserializeOwned>(request: RequestBuilder<WithoutBody>) -> Result<T> {
    Ok(serde_json::from_slice(&bytes(request)?)?)
}
