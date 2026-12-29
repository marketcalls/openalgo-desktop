//! What a sign-in takes and gives, and a broker's API plans.

/// One API plan of a broker (`Broker::rate_plans`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RatePlan {
    pub id: &'static str,
    pub label: &'static str,
    /// The limits it allows, for the trader.
    pub hint: &'static str,
}

/// Broker credentials for authentication. `Debug` is redacted.
#[derive(Clone, Default, serde::Deserialize)]
pub struct BrokerCredentials {
    pub api_key: String,
    pub api_secret: Option<String>,
    pub client_id: Option<String>,
    pub password: Option<String>,
    pub totp: Option<String>,
    pub request_token: Option<String>,
    pub auth_code: Option<String>,
    /// Second key pair of the XTS family (market-data session).
    #[serde(default)]
    pub api_key_market: Option<String>,
    #[serde(default)]
    pub api_secret_market: Option<String>,
    /// The callback address the authorize URL was built with; brokers that
    /// check it on the code exchange (Upstox) repeat it byte for byte.
    #[serde(default)]
    pub redirect_uri: Option<String>,
}

impl std::fmt::Debug for BrokerCredentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BrokerCredentials")
            .field("api_key", &"[REDACTED]")
            .field("client_id", &self.client_id.as_ref().map(|_| "[set]"))
            .finish_non_exhaustive()
    }
}

/// Authentication response from broker
#[derive(Clone)]
pub struct AuthResponse {
    pub auth_token: String,
    pub feed_token: Option<String>,
    pub user_id: String,
    pub user_name: Option<String>,
}

impl std::fmt::Debug for AuthResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuthResponse")
            .field("user_id", &self.user_id)
            .finish_non_exhaustive()
    }
}
