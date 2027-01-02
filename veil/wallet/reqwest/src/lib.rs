//! The part of `reqwest` that `midnight-base-crypto` compiles against. Every
//! request fails.

use std::{convert::Infallible, fmt};

use bytes::Bytes;
use futures_core::Stream;
pub use url::Url;

#[derive(Debug)]
pub struct Error;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("this build has no network access")
    }
}

impl std::error::Error for Error {}

#[derive(Default)]
pub struct ClientBuilder;

impl ClientBuilder {
    pub fn new() -> Self {
        ClientBuilder
    }

    pub fn user_agent(self, _: &str) -> Self {
        self
    }

    pub fn build(self) -> Result<Client, Error> {
        Ok(Client)
    }
}

pub struct Client;

impl Client {
    pub fn get(&self, _: Url) -> Request {
        Request
    }
}

pub struct Request;

impl Request {
    pub async fn send(self) -> Result<Response, Error> {
        Err(Error)
    }
}

/// Never made.
pub struct Response(Infallible);

impl Response {
    pub fn content_length(&self) -> Option<u64> {
        match self.0 {}
    }

    pub fn bytes_stream(self) -> Empty {
        match self.0 {}
    }
}

pub struct Empty(Infallible);

impl Stream for Empty {
    type Item = Result<Bytes, Error>;

    fn poll_next(
        self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        match self.0 {}
    }
}
