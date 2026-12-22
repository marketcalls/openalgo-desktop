//! Broker catalogue: every web broker id, how it signs in, and for the OAuth
//! brokers how the authorize URL is built and which callback parameter
//! carries the code. Kept apart from the adapters so the login flow can be
//! driven (and tested) without touching adapter code.

use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthType {
    /// Browser redirect to the broker, back to `/<broker>/callback`.
    OAuth,
    /// In-app form (client id, PIN or password, TOTP) posted to
    /// `/<broker>/callback`.
    Form,
}

/// Every broker the web supports, in its directory order.
pub const ALL_BROKERS: &[&str] = &[
    "aliceblue",
    "angel",
    "arrow",
    "coindcx",
    "compositedge",
    "definedge",
    "deltaexchange",
    "dhan",
    "dhan_sandbox",
    "firstock",
    "fivepaisa",
    "fivepaisaxts",
    "flattrade",
    "fyers",
    "groww",
    "hdfcsecurities",
    "hdfcsky",
    "ibulls",
    "iifl",
    "iiflcapital",
    "indmoney",
    "jainamxts",
    "kotak",
    "motilal",
    "mstock",
    "nubra",
    "nuvama",
    "paytm",
    "pocketful",
    "rmoney",
    "rupeezy",
    "sahi",
    "samco",
    "shoonya",
    "tradejini",
    "tradesmart",
    "upstox",
    "wisdom",
    "zebu",
    "zerodha",
];

/// Brokers that trade crypto around the clock (web `CRYPTO_BROKERS`): the
/// one list. Their master follows the UTC day and their session has no
/// daily boundary (`has_daily_boundary`).
pub const CRYPTO_BROKERS: &[&str] = &["coindcx", "deltaexchange"];

pub fn is_crypto(broker: &str) -> bool {
    CRYPTO_BROKERS.contains(&broker)
}

/// When a crypto contract on `underlying` settles on its expiry day (IST),
/// by the broker whose master lists it: every CoinDCX option at 08:00 UTC;
/// Delta Exchange India at 12:00 UTC, its XAUT options at 16:00 UTC. The
/// web's tables (`EXCHANGE_EXPIRY_TIMES`, `UNDERLYING_EXPIRY_TIMES`) go by
/// the exchange alone and know Delta's times only; those are also the answer
/// where no broker is named.
pub fn crypto_expiry_time(broker: Option<&str>, underlying: &str) -> chrono::NaiveTime {
    let (h, m) = match (broker, underlying) {
        (Some("coindcx"), _) => (13, 30),
        (_, "XAUT") => (21, 30),
        _ => (17, 30),
    };
    chrono::NaiveTime::from_hms_opt(h, m, 0).unwrap_or_default()
}

/// Whether `broker`'s session ends at the daily boundary (03:00 IST by
/// default), where Indian brokers' tokens expire (SES-01). A 24x7 crypto
/// broker's saved API key does not expire: its session lasts until logout
/// or until the broker refuses it (the web disables session expiry for a
/// crypto install, `DISABLE_SESSION_EXPIRY`).
pub fn has_daily_boundary(broker: &str) -> bool {
    !is_crypto(broker)
}

pub fn auth_type(broker: &str) -> AuthType {
    match broker {
        "zerodha" | "fyers" | "upstox" | "dhan" | "arrow" | "paytm" | "pocketful" | "hdfcsky"
        | "hdfcsecurities" | "flattrade" | "compositedge" | "iiflcapital" | "shoonya" | "zebu"
        | "tradesmart" | "aliceblue" | "rupeezy" | "nuvama" => AuthType::OAuth,
        _ => AuthType::Form,
    }
}

/// Brokers that sign in from the saved API key and secret alone, with no
/// extra input (web brlogin signs these in on the first visit to
/// `/<broker>/callback`): the XTS direct logins, CoinDCX, Delta Exchange and Dhan's
/// sandbox, whose access token is the saved secret. RMoney joined them when
/// it left the XTS third-party (OAuth) redirect for its Interactive key and
/// secret (web #2849). Samco also needs no
/// input but has its own connect page (the static IP check). Sahi left
/// this list with its TOTP keys (web #2441): its login card asks for the
/// code, blank for a Regular key.
pub const SAVED_KEY_BROKERS: &[&str] = &[
    "coindcx",
    "deltaexchange",
    "dhan_sandbox",
    "fivepaisaxts",
    "ibulls",
    "iifl",
    "jainamxts",
    "rmoney",
    "wisdom",
];

/// How the broker page starts a sign-in. Sent to the page (as `sign_in` on
/// `/api/broker/configured` and `/auth/broker-config`) so the page keeps no
/// list of brokers of its own that could drift from this catalogue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SignIn {
    /// `GET /<broker>/initiate-oauth`: the server records the sign-in and
    /// sends the browser to the broker's own login page.
    Redirect,
    /// `GET /<broker>/callback`: the broker's in-app page (login form,
    /// Definedge's and Nubra's OTP, Samco's connect page).
    Form,
    /// `POST /<broker>/callback` with no fields, from the broker page with
    /// its CSRF token: one action, the saved keys sign in. A `GET` of the
    /// callback (which any site can make the browser send) signs in nothing.
    SavedKeys,
}

/// The sign-in a broker uses (see [`SignIn`]).
pub fn sign_in(broker: &str) -> SignIn {
    match auth_type(broker) {
        AuthType::OAuth => SignIn::Redirect,
        AuthType::Form if SAVED_KEY_BROKERS.contains(&broker) => SignIn::SavedKeys,
        AuthType::Form => SignIn::Form,
    }
}

/// A broker authorize URL and the callback address it was built with. The
/// login flow records `redirect_uri` with the pending sign-in and hands it
/// to the code exchange (`BrokerCredentials::redirect_uri`): Upstox refuses
/// an exchange whose redirect differs from the authorize URL's by a byte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthorizeUrl {
    pub url: String,
    pub redirect_uri: String,
}

/// Whether the broker's redirect reliably carries the `state` OpenAlgo
/// sent. Dhan's consent redirect returns only `tokenId`, and the Noren
/// OAuth pages (shoonya, zebu, tradesmart, flattrade), Arrow, the HDFC
/// pair, AliceBlue and Rupeezy may drop it, and Nuvama's login address takes
/// none; a callback from these without `state` is
/// matched to the newest pending sign-in of that broker started from the
/// same browser session (single use, 3 minutes) and bound to the
/// configured account.
pub fn callback_carries_state(broker: &str) -> bool {
    !matches!(
        broker,
        "dhan"
            | "shoonya"
            | "zebu"
            | "tradesmart"
            | "flattrade"
            | "arrow"
            | "hdfcsky"
            | "hdfcsecurities"
            | "aliceblue"
            | "rupeezy"
            | "nuvama"
    )
}

/// Brokers whose sign-in is bound to a client id the trader enters
/// separately (the Profile broker form shows the field for these): their
/// redirect may drop `state` and their API key does not carry the account.
pub const CLIENT_ID_BROKERS: &[&str] = &[
    "arrow",
    "hdfcsky",
    "hdfcsecurities",
    "aliceblue",
    "rupeezy",
    "nuvama",
];

/// The trading account the stored credentials name, for brokers whose
/// configuration carries it: Dhan and the Noren family take
/// `client_id:::key` as the API key or a separate client id; Nubra's API
/// key is the registered mobile number the account signs in with. A
/// sign-in that comes back for a different account is refused (a forged
/// callback, or an OTP sent to a number saved over since). `None` for
/// brokers whose client-id field means something else (Fyers' app id) or
/// is not stored.
pub fn configured_account(broker: &str, api_key: &str, client_id: Option<&str>) -> Option<String> {
    if broker == "nubra" {
        let phone = api_key.trim();
        return (!phone.is_empty()).then(|| phone.to_string());
    }
    let client = client_id
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .map(str::to_string);
    // Arrow, the HDFC pair, AliceBlue, Rupeezy and Nuvama: the client id, when the
    // trader entered one.
    if CLIENT_ID_BROKERS.contains(&broker) {
        return client;
    }
    if !matches!(
        broker,
        "dhan" | "shoonya" | "zebu" | "tradesmart" | "flattrade"
    ) {
        return None;
    }
    client.or_else(|| {
        api_key
            .split_once(":::")
            .map(|(c, _)| c.trim().to_string())
            .filter(|c| !c.is_empty())
    })
}

/// A broker-issued login id inside the address a sign-in starts at, which
/// the callback may repeat: Dhan's `consentAppId`.
pub fn login_binding(broker: &str, login_url: &str) -> Option<String> {
    if !matches!(broker, "dhan") {
        return None;
    }
    let u = url::Url::parse(login_url).ok()?;
    let id = u
        .query_pairs()
        .find(|(k, _)| k == "consentAppId")
        .map(|(_, v)| v.into_owned())
        .filter(|v| !v.is_empty());
    id
}

/// The login id a callback repeats, when it does (see [`login_binding`]).
pub fn callback_binding(broker: &str, params: &HashMap<String, String>) -> Option<String> {
    if !matches!(broker, "dhan") {
        return None;
    }
    ["consentAppId", "consent_app_id", "consentId"]
        .iter()
        .find_map(|k| params.get(*k).filter(|v| !v.is_empty()).cloned())
}

/// Brokers whose sign-in returns by a form POST to `/<broker>/callback`
/// (XTS third-party login: `session=` in the body, `state` on the return
/// URL's query).
pub fn posts_callback(broker: &str) -> bool {
    matches!(broker, "compositedge")
}

/// Brokers that send a login OTP when their login page opens (web GET
/// `/<broker>/callback`): Definedge and Nubra. That GET is login-limited
/// like the form POST, since each one sends the trader a message.
pub fn sends_login_otp(broker: &str) -> bool {
    matches!(broker, "definedge" | "nubra")
}

/// A ready access token on a callback address instead of a code
/// (tradesmart's manual fallback `?access_token=..&uid=..`): the token and
/// the user id when given.
pub fn pasted_token(
    broker: &str,
    params: &HashMap<String, String>,
) -> Option<(String, Option<String>)> {
    let get = |k: &str| {
        params
            .get(k)
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    };
    match broker {
        "tradesmart" => get("access_token").map(|t| (t, get("uid"))),
        _ => None,
    }
}

/// Authorize URL with the server-generated `state`, or `None` when the
/// broker has no static OAuth URL (`Broker::begin_login` may build one).
pub fn authorize_url(
    broker: &str,
    api_key: &str,
    redirect_url: &str,
    state: &str,
) -> Option<AuthorizeUrl> {
    let url = authorize_url_string(broker, api_key, redirect_url, state)?;
    Some(AuthorizeUrl {
        url,
        redirect_uri: redirect_url.to_string(),
    })
}

/// A Noren family broker's authorize URL, from its own configuration.
fn noren_authorize_url(broker: &str, api_key: &str, state: &str) -> Option<String> {
    use crate::brokers::{flattrade, shoonya, tradesmart, zebu};
    let config = match broker {
        "shoonya" => shoonya::config(),
        "zebu" => zebu::config(),
        "tradesmart" => tradesmart::config(),
        "flattrade" => flattrade::config(),
        _ => return None,
    };
    crate::brokers::families::noren::authorize_url(config, api_key, state)
}

fn authorize_url_string(
    broker: &str,
    api_key: &str,
    redirect_url: &str,
    state: &str,
) -> Option<String> {
    let enc = |s: &str| urlencoding::encode(s).into_owned();
    match broker {
        // Kite returns `redirect_params` verbatim on the callback query.
        "zerodha" => Some(format!(
            "https://kite.zerodha.com/connect/login?v=3&api_key={}&redirect_params={}",
            enc(api_key),
            enc(&format!("state={}", state))
        )),
        "fyers" => Some(format!(
            "https://api-t1.fyers.in/api/v3/generate-authcode?client_id={}&redirect_uri={}&response_type=code&state={}",
            enc(api_key),
            enc(redirect_url),
            enc(state)
        )),
        // The code exchange repeats this redirect byte for byte.
        "upstox" => Some(format!(
            "https://api.upstox.com/v2/login/authorization/dialog?response_type=code&client_id={}&redirect_uri={}&state={}",
            enc(api_key),
            enc(redirect_url),
            enc(state)
        )),
        // Arrow appends the request token to the registered redirect URL.
        // `state` is passed so the callback check can match it; Arrow must
        // echo it back for the sign-in to complete (the web's login URL has
        // no state at all).
        "arrow" => Some(format!(
            "https://app.arrow.trade/app/login?appID={}&state={}",
            enc(api_key),
            enc(state)
        )),
        // OAuth 2.0 on Pocketful's API host (web openalgo#2467).
        "pocketful" => Some(crate::brokers::pocketful::auth::authorize_url(
            api_key,
            redirect_url,
            state,
        )),
        // Paytm Money returns `requestToken` and echoes `state`.
        "paytm" => Some(format!(
            "https://login.paytmmoney.com/merchant-login?apiKey={}&state={}",
            enc(api_key),
            enc(state)
        )),
        // HDFC Sky (web BrokerSelect.tsx builds `/oapi/v1/login?api_key=`).
        // The callback must echo `state` for the sign-in to complete.
        "hdfcsky" => Some(format!(
            "https://developer.hdfcsky.com/oapi/v1/login?api_key={}&state={}",
            enc(api_key),
            enc(state)
        )),
        // InvestRight hosts the login; the callback must echo `state`.
        "hdfcsecurities" => Some(format!(
            "https://developer.hdfcsec.com/oapi/v1/login?api_key={}&state={}",
            enc(api_key),
            enc(state)
        )),
        // XTS third-party login; the session comes back as `session`.
        "compositedge" => {
            crate::brokers::families::xts::thirdparty_url(broker, api_key, redirect_url, state)
        }
        // Noren family: the authorize URL takes the app key (the half
        // after `:::` of a `userid:::key` entry).
        "shoonya" | "zebu" | "tradesmart" | "flattrade" => noren_authorize_url(broker, api_key, state),
        // IIFL Capital: appkey + both redirect casings; `state` rides on
        // the callback URL.
        "iiflcapital" => Some(crate::brokers::iiflcapital::auth::login_url(
            api_key,
            redirect_url,
            state,
        )),
        // AliceBlue V2: the vendor login page takes only the app code and
        // redirects back with authCode and userId (no state round trip).
        "aliceblue" => Some(format!(
            "https://ant.aliceblueonline.com/?appcode={}",
            enc(api_key)
        )),
        // Rupeezy Vortex SSO: the application id, and `state` so the
        // callback can match it when Rupeezy echoes it (the web's address
        // has none; the redirect carries the code as `auth`).
        "rupeezy" => Some(format!(
            "https://flow.rupeezy.in?applicationId={}&state={}",
            enc(api_key),
            enc(state)
        )),
        // Nuvama API Connect: the API key only; Nuvama returns to the
        // redirect URL registered for the key with `request_id` and takes no
        // state (web `login_url`).
        "nuvama" => Some(format!(
            "https://www.nuvamawealth.com/api-connect/login?api_key={}",
            enc(api_key)
        )),
        _ => None,
    }
}

/// Which `BrokerCredentials` field a login-form field fills.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CredentialSlot {
    /// `client_id`: user id, client code, mobile number.
    ClientId,
    /// `password`: password, PIN, MPIN, or a pasted access token.
    Password,
    /// `totp`: TOTP, two-factor code, OTP.
    Totp,
    /// Date of birth (Motilal's second factor, `DD/MM/YYYY`), carried in
    /// `auth_code`: a form login has no OAuth code.
    Dob,
}

/// The credential a form field name fills (web field names).
pub fn credential_slot(name: &str) -> Option<CredentialSlot> {
    match name {
        "userid" | "clientid" | "client_id" | "mobile" | "mobilenumber" => {
            Some(CredentialSlot::ClientId)
        }
        "pin" | "password" | "mpin" | "access_token" => Some(CredentialSlot::Password),
        "totp" | "twofa" | "otp" => Some(CredentialSlot::Totp),
        "dob" => Some(CredentialSlot::Dob),
        _ => None,
    }
}

/// One field of a broker's in-app login form.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct LoginField {
    /// Form field name posted to `/<broker>/callback`.
    pub name: &'static str,
    /// Label shown to the trader.
    pub label: &'static str,
    /// Masked input; never echoed back.
    pub secret: bool,
    pub required: bool,
}

/// A field typed in clear and required.
const fn shown(name: &'static str, label: &'static str) -> LoginField {
    LoginField {
        name,
        label,
        secret: false,
        required: true,
    }
}

/// A masked field, required.
const fn masked(name: &'static str, label: &'static str) -> LoginField {
    LoginField {
        name,
        label,
        secret: true,
        required: true,
    }
}

/// A masked field the trader may leave empty.
const fn masked_optional(name: &'static str, label: &'static str) -> LoginField {
    LoginField {
        name,
        label,
        secret: true,
        required: false,
    }
}

/// Firstock: user id, password and TOTP typed at each login (the
/// stored API key is the vendor code, the secret the API key).
const FIRSTOCK_LOGIN: &[LoginField] = &[
    shown("userid", "Firstock user id"),
    masked("password", "Password"),
    masked_optional("totp", "TOTP"),
];

/// 5paisa (web BrokerTOTP.tsx): login email, PIN and TOTP typed at
/// each login; the stored API key is `api_key:::user_id:::client_id`
/// and the secret the app's encryption key.
const FIVEPAISA_LOGIN: &[LoginField] = &[
    shown("userid", "5paisa login email"),
    masked("pin", "PIN"),
    masked("totp", "TOTP from your authenticator app"),
];

/// Groww: TOTP for a TOTP API key, or a pasted access token; with
/// neither, the stored API key and secret sign in (approval flow).
const GROWW_LOGIN: &[LoginField] = &[
    masked_optional("totp", "TOTP (if your Groww API key uses TOTP)"),
    masked_optional("password", "Access token (if you paste one from Groww)"),
];

/// Kotak Neo (web BrokerTOTP.tsx): the stored API key is the UCC and
/// the secret the Neo access token; the form carries the mobile
/// number and TOTP (step one) and the MPIN (step two), posted
/// together as on the web.
const KOTAK_LOGIN: &[LoginField] = &[
    shown("mobile", "Mobile number"),
    masked("totp", "TOTP from the Kotak NEO app"),
    masked("mpin", "MPIN"),
];

/// INDmoney (INDstocks): the stored API key is the Client ID; MPIN and
/// TOTP mint a 24-hour token. Both are optional because a pasted
/// token saved as the API secret signs in without them.
const INDMONEY_LOGIN: &[LoginField] = &[
    masked_optional("mpin", "MPIN"),
    masked_optional("totp", "TOTP from your authenticator app"),
];

/// Nubra (web authenticate_broker, the phone-OTP flow): the stored
/// API key is the registered mobile number and the secret the MPIN;
/// opening the login page sends an SMS OTP and the form posts it as
/// `otp` (`totp` is accepted too, as on the web).
const NUBRA_LOGIN: &[LoginField] = &[masked("otp", "OTP sent to your registered mobile number")];

/// Tradejini (web BrokerTOTP form): the CubePlus login PIN goes in
/// `password`, the authenticator code in `twofa`. The stored API key
/// is the individual app's API key.
const TRADEJINI_LOGIN: &[LoginField] = &[
    masked("password", "CubePlus login PIN"),
    masked("twofa", "TOTP"),
];

/// Definedge (web brlogin): opening the login page sends an OTP to
/// the registered mobile/email; the form posts it as `otp`.
const DEFINEDGE_LOGIN: &[LoginField] = &[masked("otp", "OTP sent to your registered mobile/email")];

/// mStock Type B (web brlogin): the stored API key is the client
/// code; password and TOTP are posted together.
const MSTOCK_LOGIN: &[LoginField] = &[
    masked("password", "mStock password"),
    masked("totp", "TOTP"),
];

/// Dhan signs in by consent redirect; a pasted access token (web
/// brlogin `access_token`) is accepted through the form instead.
const DHAN_LOGIN: &[LoginField] = &[masked(
    "access_token",
    "Access token (if you paste one from Dhan)",
)];

/// Motilal Oswal: client code, password, date of birth (the 2FA
/// field, DD/MM/YYYY) and the authenticator TOTP.
const MOTILAL_LOGIN: &[LoginField] = &[
    shown("userid", "User ID"),
    masked("password", "Password"),
    masked("dob", "Date of birth (DD/MM/YYYY)"),
    masked_optional("totp", "TOTP"),
];

/// Sahi (web BrokerTOTP.tsx, #2441): the code a TOTP key needs at each
/// login; a Regular key, approved in Sahi's API Dashboard, leaves it blank
/// and nothing is sent. The stored keys are the key id and the secret.
const SAHI_LOGIN: &[LoginField] = &[masked_optional("totp", "TOTP code")];

/// Extra fields a broker's login form shows (beyond the stored API key and
/// secret). Empty for brokers that sign in by redirect or need nothing.
pub fn login_fields(broker: &str) -> &'static [LoginField] {
    match broker {
        "firstock" => FIRSTOCK_LOGIN,
        "fivepaisa" => FIVEPAISA_LOGIN,
        "groww" => GROWW_LOGIN,
        "kotak" => KOTAK_LOGIN,
        "indmoney" => INDMONEY_LOGIN,
        "nubra" => NUBRA_LOGIN,
        "tradejini" => TRADEJINI_LOGIN,
        "definedge" => DEFINEDGE_LOGIN,
        "mstock" => MSTOCK_LOGIN,
        "dhan" => DHAN_LOGIN,
        "motilal" => MOTILAL_LOGIN,
        "sahi" => SAHI_LOGIN,
        // Samco Trade API v3.2 signs in server to server with the stored API
        // key and secret; the form has no fields (web SamcoAuth page).
        _ => &[],
    }
}

/// The authorization code on a callback query, per broker.
///
/// Zerodha sends `request_token` (the desktop used to read `code`, which Kite
/// never sends, so Zerodha login could not succeed). Fyers sends `auth_code`
/// and also an unrelated `code=200`, so it must not fall back to `code`.
pub fn extract_code(broker: &str, params: &HashMap<String, String>) -> Option<String> {
    let get = |k: &str| params.get(k).filter(|v| !v.is_empty()).cloned();
    match broker {
        "zerodha" => get("request_token"),
        "fyers" => get("auth_code"),
        // Dhan consent redirect (web brlogin accepts all three spellings).
        "dhan" | "dhan_sandbox" => get("tokenId")
            .or_else(|| get("token_id"))
            .or_else(|| get("token")),
        "compositedge" => get("session"),
        "paytm" => get("requestToken")
            .or_else(|| get("request_token"))
            .or_else(|| get("code")),
        "arrow" | "hdfcsecurities" | "hdfcsky" => get("request_token")
            .or_else(|| get("requestToken"))
            .or_else(|| get("request-token"))
            .or_else(|| get("code")),
        // IIFL Capital sends `authCode` and `clientId` (web brlogin
        // spellings). The adapter receives one code string, so both travel
        // as `<clientId>:::<authCode>`; without a client id the bare code is
        // passed and the adapter falls back to the stored client id / key.
        "iiflcapital" => {
            let code = get("authCode")
                .or_else(|| get("authcode"))
                .or_else(|| get("auth_code"))
                .or_else(|| get("code"))?;
            let client = get("clientId")
                .or_else(|| get("clientid"))
                .or_else(|| get("client_id"))
                .or_else(|| get("clientCode"))
                .or_else(|| get("clientcode"));
            Some(match client {
                Some(c) => format!(
                    "{}{}{}",
                    c.trim(),
                    crate::brokers::iiflcapital::auth::CODE_SEPARATOR,
                    code.trim()
                ),
                None => code,
            })
        }
        // AliceBlue: the checksum needs both, so they travel together as
        // `userId:authCode` (user ids are alphanumeric).
        "aliceblue" => match (get("userId"), get("authCode")) {
            (Some(user), Some(code)) => Some(format!("{}:{}", user, code)),
            _ => None,
        },
        // Rupeezy Vortex SSO returns the code as `auth` (web brlogin also
        // accepts `code`).
        "rupeezy" => get("auth").or_else(|| get("code")),
        // Nuvama's User Login Flow returns `request_id` (web brlogin also
        // accepts `requestId` and `reqId`).
        "nuvama" => get("request_id")
            .or_else(|| get("requestId"))
            .or_else(|| get("reqId")),
        _ => get("code").or_else(|| get("request_token")),
    }
}

/// The trader's sentence for a callback the broker sent back without a
/// usable code (an OAuth `error`, a blank code), for a broker whose web
/// login reads them (Pocketful, web openalgo#2467); `None` elsewhere, and
/// for a callback that carries its code. Asked only after the callback's
/// `state` matched a sign-in started here.
pub fn callback_refusal(broker: &str, params: &HashMap<String, String>) -> Option<&'static str> {
    match broker {
        "pocketful" => crate::brokers::pocketful::auth::callback_refusal(params),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect()
    }

    #[test]
    fn zerodha_uses_request_token() {
        let p = q(&[
            ("status", "success"),
            ("request_token", "rt123"),
            ("action", "login"),
            ("code", "ignored"),
        ]);
        assert_eq!(extract_code("zerodha", &p).as_deref(), Some("rt123"));
        assert_eq!(extract_code("zerodha", &q(&[("code", "x")])), None);
    }

    #[test]
    fn fyers_uses_auth_code_not_status_code() {
        let p = q(&[("s", "ok"), ("code", "200"), ("auth_code", "ac1")]);
        assert_eq!(extract_code("fyers", &p).as_deref(), Some("ac1"));
    }

    #[test]
    fn urls_carry_state() {
        let z = authorize_url(
            "zerodha",
            "kkey",
            "http://127.0.0.1:5000/zerodha/callback",
            "st1",
        )
        .unwrap()
        .url;
        assert!(z.contains("api_key=kkey"));
        assert!(z.contains("redirect_params=state%3Dst1"));
        let f = authorize_url(
            "fyers",
            "APP-100",
            "http://127.0.0.1:5000/fyers/callback",
            "st2",
        )
        .unwrap();
        assert_eq!(f.redirect_uri, "http://127.0.0.1:5000/fyers/callback");
        let f = f.url;
        assert!(f.contains("state=st2"));
        assert!(f.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A5000%2Ffyers%2Fcallback"));
        assert!(authorize_url("angel", "k", "r", "s").is_none());
    }

    #[test]
    fn groww_login_fields_are_optional_secrets() {
        let f = login_fields("groww");
        assert_eq!(f.len(), 2);
        assert_eq!((f[0].name, f[1].name), ("totp", "password"));
        assert!(f.iter().all(|x| x.secret && !x.required));
        assert_eq!(auth_type("groww"), AuthType::Form);
        assert!(login_fields("zerodha").is_empty());
    }

    #[test]
    fn dhan_uses_token_id() {
        let p = q(&[("tokenId", "tid-1"), ("code", "x")]);
        assert_eq!(extract_code("dhan", &p).as_deref(), Some("tid-1"));
        assert_eq!(
            extract_code("dhan", &q(&[("token_id", "t2")])).as_deref(),
            Some("t2")
        );
        assert_eq!(extract_code("dhan", &q(&[("code", "x")])), None);
        assert_eq!(auth_type("kotak"), AuthType::Form);
        assert_eq!(auth_type("dhan_sandbox"), AuthType::Form);
        // The sandbox signs in with the stored token alone.
        assert!(login_fields("dhan_sandbox").is_empty());
        assert_eq!(login_fields("dhan")[0].name, "access_token");
        assert_eq!(
            credential_slot("access_token"),
            Some(CredentialSlot::Password)
        );
        assert_eq!(credential_slot("mobile"), Some(CredentialSlot::ClientId));
        assert_eq!(credential_slot("otp"), Some(CredentialSlot::Totp));
        assert!(!callback_carries_state("dhan"));
        assert!(!callback_carries_state("shoonya"));
        assert!(callback_carries_state("upstox"));
        assert!(posts_callback("compositedge") && !posts_callback("zerodha"));
        // RMoney left the third-party redirect for its key and secret
        // (web #2849): nothing comes back to its callback.
        assert!(!posts_callback("rmoney"));
        let p = q(&[("access_token", "tok"), ("uid", "U1")]);
        assert_eq!(
            pasted_token("tradesmart", &p),
            Some(("tok".to_string(), Some("U1".to_string())))
        );
        assert_eq!(pasted_token("zerodha", &p), None);
        assert_eq!(
            configured_account("dhan", "1100:::app", None).as_deref(),
            Some("1100")
        );
        assert_eq!(
            configured_account("shoonya", "U1:::k", Some(" FA1 ")).as_deref(),
            Some("FA1")
        );
        assert_eq!(configured_account("fyers", "app", Some("XY-100")), None);
        assert!(!callback_carries_state("aliceblue"));
        assert_eq!(
            configured_account("aliceblue", "key", Some("AB1")).as_deref(),
            Some("AB1")
        );
        assert_eq!(configured_account("aliceblue", "key", None), None);
        assert_eq!(configured_account("zebu", "k", None), None);
        // Nubra: the registered mobile number saved as the API key.
        assert_eq!(
            configured_account("nubra", " 9999999999 ", Some("x")).as_deref(),
            Some("9999999999")
        );
        assert_eq!(configured_account("nubra", " ", None), None);
        assert_eq!(
            login_binding(
                "dhan",
                "https://auth.dhan.co/login/consentApp-login?consentAppId=c-1"
            )
            .as_deref(),
            Some("c-1")
        );
        assert_eq!(login_binding("zerodha", "https://x/?consentAppId=c"), None);
        assert_eq!(
            callback_binding("dhan", &q(&[("consentAppId", "c-1")])).as_deref(),
            Some("c-1")
        );
    }

    #[test]
    fn kotak_login_fields_are_mobile_totp_mpin() {
        let f = login_fields("kotak");
        let names: Vec<&str> = f.iter().map(|x| x.name).collect();
        assert_eq!(names, ["mobile", "totp", "mpin"]);
        assert!(f.iter().all(|x| x.required));
        assert!(!f[0].secret && f[1].secret && f[2].secret);
        let m: Vec<&str> = login_fields("mstock").iter().map(|x| x.name).collect();
        assert_eq!(m, ["password", "totp"]);
        assert_eq!(auth_type("mstock"), AuthType::Form);
    }

    #[test]
    fn noren_family_sign_in() {
        for b in ["shoonya", "zebu", "tradesmart", "flattrade"] {
            assert_eq!(auth_type(b), AuthType::OAuth, "{}", b);
            let u = authorize_url(b, "U1:::APPKEY", "r", "st9").unwrap().url;
            assert!(u.contains("APPKEY") && u.ends_with("state=st9"), "{}", u);
            assert!(!u.contains("U1"));
        }
        assert!(authorize_url("zebu", "k", "r", "s")
            .unwrap()
            .url
            .starts_with("https://go.mynt.in/OAuthlogin/authorize/oauth?client_id=k"));
        // A key with nothing after `:::` builds no address (web zebu,
        // openalgo#2647): the adapter's `begin_login` refuses it instead.
        for b in ["shoonya", "zebu", "tradesmart", "flattrade"] {
            for key in ["U1:::", ":::", " ::: "] {
                assert!(authorize_url(b, key, "r", "s").is_none(), "{} {:?}", b, key);
            }
        }
        assert_eq!(auth_type("firstock"), AuthType::Form);
        let f = login_fields("firstock");
        assert_eq!(
            f.iter().map(|x| x.name).collect::<Vec<_>>(),
            ["userid", "password", "totp"]
        );
        assert!(f[1].secret && !f[0].secret);
        let p = q(&[("code", "c1"), ("state", "s")]);
        assert_eq!(extract_code("shoonya", &p).as_deref(), Some("c1"));
    }

    #[test]
    fn arrow_login_url_and_request_token() {
        assert_eq!(auth_type("arrow"), AuthType::OAuth);
        let u = authorize_url("arrow", "APP 1", "r", "st5").unwrap().url;
        assert_eq!(
            u,
            "https://app.arrow.trade/app/login?appID=APP%201&state=st5"
        );
        // Arrow sends `request-token` (hyphen); the other spellings are
        // fallbacks the web also accepts.
        let p = q(&[("request-token", "rt9"), ("checksum", "x")]);
        assert_eq!(extract_code("arrow", &p).as_deref(), Some("rt9"));
        assert_eq!(
            extract_code("arrow", &q(&[("code", "c2")])).as_deref(),
            Some("c2")
        );
        assert!(login_fields("arrow").is_empty());
    }

    #[test]
    fn pocketful_oauth2_url_and_code() {
        let u = authorize_url(
            "pocketful",
            "cid-1",
            "http://127.0.0.1:5000/pocketful/callback",
            "st7",
        )
        .unwrap()
        .url;
        // Web test_pocketful_auth.py::test_the_sign_in_starts_on_the_new_host_as_pocketfuls_portal_opens_it
        assert_eq!(
            u,
            "https://algo.pocketful.in/oauth2/auth?client_id=cid-1&redirect_uri=http%3A%2F%2F127.0.0.1%3A5000%2Fpocketful%2Fcallback&response_type=code&scope=orders%20holdings&state=st7"
        );
        // ::test_a_value_that_could_add_a_parameter_is_encoded
        let evil = authorize_url(
            "pocketful",
            "A&state=evil",
            "http://127.0.0.1:5000/pocketful/callback",
            "st-2",
        )
        .unwrap()
        .url;
        let pairs: Vec<(String, String)> = url::Url::parse(&evil)
            .unwrap()
            .query_pairs()
            .into_owned()
            .collect();
        assert!(pairs.contains(&("client_id".into(), "A&state=evil".into())));
        assert_eq!(
            pairs.iter().filter(|(k, _)| k == "state").count(),
            1,
            "{}",
            evil
        );
        let a = authorize_url(
            "pocketful",
            "cid-1",
            "http://127.0.0.1:5500/pocketful/callback",
            "s",
        )
        .unwrap();
        assert_eq!(a.redirect_uri, "http://127.0.0.1:5500/pocketful/callback");
        let creds = crate::brokers::BrokerCredentials {
            redirect_uri: Some(a.redirect_uri),
            ..Default::default()
        };
        assert_eq!(
            crate::brokers::pocketful::redirect_uri(&creds),
            "http://127.0.0.1:5500/pocketful/callback"
        );
        assert_eq!(
            crate::brokers::pocketful::redirect_uri(&Default::default()),
            "http://127.0.0.1:5000/pocketful/callback"
        );
        assert_eq!(auth_type("pocketful"), AuthType::OAuth);
        let p = q(&[("code", "c9"), ("state", "st7")]);
        assert_eq!(extract_code("pocketful", &p).as_deref(), Some("c9"));
    }

    #[test]
    fn paytm_sign_in() {
        assert_eq!(auth_type("paytm"), AuthType::OAuth);
        let u = authorize_url(
            "paytm",
            "pk 1",
            "http://127.0.0.1:5000/paytm/callback",
            "st7",
        )
        .unwrap()
        .url;
        assert_eq!(
            u,
            "https://login.paytmmoney.com/merchant-login?apiKey=pk%201&state=st7"
        );
        let p = q(&[("requestToken", "rt9"), ("state", "st7"), ("code", "x")]);
        assert_eq!(extract_code("paytm", &p).as_deref(), Some("rt9"));
        assert_eq!(
            extract_code("paytm", &q(&[("request_token", "rt2")])).as_deref(),
            Some("rt2")
        );
        assert_eq!(
            extract_code("paytm", &q(&[("code", "c3")])).as_deref(),
            Some("c3")
        );
        assert_eq!(extract_code("paytm", &q(&[("state", "s")])), None);
        assert!(login_fields("paytm").is_empty());
    }

    #[test]
    fn hdfcsky_login_url_and_callback_token() {
        assert_eq!(auth_type("hdfcsky"), AuthType::OAuth);
        let u = authorize_url("hdfcsky", "key 1", "r", "st7").unwrap().url;
        assert_eq!(
            u,
            "https://developer.hdfcsky.com/oapi/v1/login?api_key=key%201&state=st7"
        );
        for k in ["request_token", "requestToken", "request-token", "code"] {
            let p = q(&[(k, "rt9"), ("state", "st7")]);
            assert_eq!(extract_code("hdfcsky", &p).as_deref(), Some("rt9"), "{}", k);
        }
        assert!(login_fields("hdfcsky").is_empty());
    }

    #[test]
    fn hdfcsecurities_login_url_and_code() {
        assert_eq!(auth_type("hdfcsecurities"), AuthType::OAuth);
        let u = authorize_url("hdfcsecurities", "key 1", "r", "st5")
            .unwrap()
            .url;
        assert_eq!(
            u,
            "https://developer.hdfcsec.com/oapi/v1/login?api_key=key%201&state=st5"
        );
        for k in ["request_token", "requestToken", "request-token", "code"] {
            let p = q(&[(k, "rt9"), ("state", "st5")]);
            assert_eq!(extract_code("hdfcsecurities", &p).as_deref(), Some("rt9"));
        }
        assert!(login_fields("hdfcsecurities").is_empty());
    }

    #[test]
    fn fivepaisa_login_fields_are_email_pin_totp() {
        assert_eq!(auth_type("fivepaisa"), AuthType::Form);
        let f = login_fields("fivepaisa");
        let names: Vec<&str> = f.iter().map(|x| x.name).collect();
        assert_eq!(names, ["userid", "pin", "totp"]);
        assert!(f.iter().all(|x| x.required));
        assert!(!f[0].secret && f[1].secret && f[2].secret);
    }

    #[test]
    fn indmoney_login_fields_are_mpin_and_totp() {
        assert_eq!(auth_type("indmoney"), AuthType::Form);
        let f = login_fields("indmoney");
        assert_eq!(
            f.iter().map(|x| x.name).collect::<Vec<_>>(),
            ["mpin", "totp"]
        );
        assert!(f.iter().all(|x| x.secret && !x.required));
    }

    #[test]
    fn nubra_signs_in_with_the_sms_otp() {
        assert_eq!(auth_type("nubra"), AuthType::Form);
        let f = login_fields("nubra");
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].name, "otp");
        assert_eq!(credential_slot(f[0].name), Some(CredentialSlot::Totp));
        assert!(f[0].secret && f[0].required);
        assert!(authorize_url("nubra", "k", "r", "s").is_none());
        assert!(sends_login_otp("nubra") && sends_login_otp("definedge"));
        assert!(!sends_login_otp("angel") && !sends_login_otp("zerodha"));
    }

    #[test]
    fn tradejini_login_fields_are_pin_and_totp() {
        assert_eq!(auth_type("tradejini"), AuthType::Form);
        let f = login_fields("tradejini");
        assert_eq!(
            f.iter().map(|x| x.name).collect::<Vec<_>>(),
            ["password", "twofa"]
        );
        assert!(f.iter().all(|x| x.secret && x.required));
        assert!(authorize_url("tradejini", "k", "r", "s").is_none());
    }

    #[test]
    fn iiflcapital_sign_in() {
        assert_eq!(auth_type("iiflcapital"), AuthType::OAuth);
        let u = authorize_url(
            "iiflcapital",
            "CL1:::APPKEY",
            "http://127.0.0.1:5000/iiflcapital/callback",
            "st7",
        )
        .unwrap()
        .url;
        assert_eq!(
            u,
            "https://markets.iiflcapital.com/?v=1&appkey=APPKEY&redirecturl=http://127.0.0.1:5000/iiflcapital/callback?state=st7&redirectUrl=http://127.0.0.1:5000/iiflcapital/callback?state=st7"
        );
        let p = q(&[("authCode", "ac9"), ("clientId", "778"), ("state", "s")]);
        assert_eq!(
            extract_code("iiflcapital", &p).as_deref(),
            Some("778:::ac9")
        );
        let p = q(&[("authcode", "ac9"), ("clientcode", "779")]);
        assert_eq!(
            extract_code("iiflcapital", &p).as_deref(),
            Some("779:::ac9")
        );
        let p = q(&[("code", "ac1")]);
        assert_eq!(extract_code("iiflcapital", &p).as_deref(), Some("ac1"));
        assert_eq!(extract_code("iiflcapital", &q(&[("clientId", "1")])), None);
        assert!(login_fields("iiflcapital").is_empty());
    }

    #[test]
    fn batch_a_sign_in() {
        assert_eq!(auth_type("aliceblue"), AuthType::OAuth);
        assert_eq!(
            authorize_url("aliceblue", "APP1", "r", "s")
                .map(|a| a.url)
                .as_deref(),
            Some("https://ant.aliceblueonline.com/?appcode=APP1")
        );
        let p = q(&[("authCode", "ac9"), ("userId", "AB123")]);
        assert_eq!(extract_code("aliceblue", &p).as_deref(), Some("AB123:ac9"));
        assert_eq!(extract_code("aliceblue", &q(&[("authCode", "x")])), None);
        for b in ["definedge", "mstock", "motilal", "samco"] {
            assert_eq!(auth_type(b), AuthType::Form, "{}", b);
        }
        let names = |b| login_fields(b).iter().map(|f| f.name).collect::<Vec<_>>();
        assert_eq!(names("definedge"), ["otp"]);
        assert_eq!(names("mstock"), ["password", "totp"]);
        assert_eq!(names("motilal"), ["userid", "password", "dob", "totp"]);
        assert!(names("samco").is_empty());
        assert!(!login_fields("motilal")[3].required);
        assert_eq!(names("sahi"), ["totp"]);
        assert!(!login_fields("sahi")[0].required);
        assert!(!callback_carries_state("aliceblue"));
        assert!(CLIENT_ID_BROKERS.contains(&"aliceblue"));
        assert_eq!(credential_slot("dob"), Some(CredentialSlot::Dob));
    }

    /// The sign-in the broker page is told to start agrees with the rest of
    /// the catalogue and with the adapter: a redirect broker has an
    /// authorize address (or builds one in `begin_login`), a saved-keys
    /// broker asks for nothing and its adapter signs in from keys alone, and
    /// every other broker whose adapter needs nothing more is a saved-keys
    /// one (Samco aside: its connect page checks the static IP).
    #[test]
    fn sign_in_kind_matches_the_catalogue() {
        use crate::brokers::types::LoginKind;
        let reg = crate::brokers::BrokerRegistry::new();
        for b in ALL_BROKERS {
            let keys_only = matches!(
                reg.get(b).unwrap().login_kind(),
                LoginKind::ApiKeySecret | LoginKind::AccessToken
            );
            match sign_in(b) {
                SignIn::Redirect => {
                    assert_eq!(auth_type(b), AuthType::OAuth, "{}", b);
                    assert!(
                        authorize_url(b, "k:::k", "r", "s").is_some() || *b == "dhan",
                        "{}",
                        b
                    );
                }
                SignIn::SavedKeys => {
                    assert_eq!(auth_type(b), AuthType::Form, "{}", b);
                    assert!(login_fields(b).is_empty(), "{}", b);
                    assert!(keys_only, "{}", b);
                }
                SignIn::Form => {
                    assert_eq!(auth_type(b), AuthType::Form, "{}", b);
                    assert!(
                        !(keys_only && login_fields(b).is_empty()) || *b == "samco",
                        "{} signs in from the saved keys alone",
                        b
                    );
                }
            }
        }
        // The page's own list missed these (and RMoney, a saved-keys broker
        // since web #2849), so their Connect went to the callback with no
        // sign-in started.
        for b in ["shoonya", "zebu", "tradesmart"] {
            assert_eq!(sign_in(b), SignIn::Redirect, "{}", b);
        }
        for b in [
            "fivepaisaxts",
            "jainamxts",
            "ibulls",
            "iifl",
            "rmoney",
            "wisdom",
        ] {
            assert_eq!(sign_in(b), SignIn::SavedKeys, "{}", b);
        }
        // Sahi's card asks for a TOTP key's code (web #2441).
        assert_eq!(sign_in("sahi"), SignIn::Form);
        assert_eq!(sign_in("deltaexchange"), SignIn::SavedKeys);
        assert_eq!(sign_in("dhan_sandbox"), SignIn::SavedKeys);
        // XTS members that sign in by redirect stay redirects.
        assert_eq!(sign_in("compositedge"), SignIn::Redirect);
        assert_eq!(sign_in("angel"), SignIn::Form);
        assert_eq!(sign_in("groww"), SignIn::Form);
        assert_eq!(sign_in("samco"), SignIn::Form);
        assert_eq!(serde_json::to_value(SignIn::Redirect).unwrap(), "redirect");
        assert_eq!(serde_json::to_value(SignIn::Form).unwrap(), "form");
        assert_eq!(
            serde_json::to_value(SignIn::SavedKeys).unwrap(),
            "saved_keys"
        );
    }

    #[test]
    fn rupeezy_login_url_and_auth_code() {
        assert_eq!(auth_type("rupeezy"), AuthType::OAuth);
        assert_eq!(sign_in("rupeezy"), SignIn::Redirect);
        let u = authorize_url("rupeezy", "app 1", "r", "st5").unwrap().url;
        assert_eq!(u, "https://flow.rupeezy.in?applicationId=app%201&state=st5");
        // The code comes back as `auth`; `code` is the web's fallback.
        let p = q(&[("auth", "a9"), ("code", "c1"), ("state", "st5")]);
        assert_eq!(extract_code("rupeezy", &p).as_deref(), Some("a9"));
        assert_eq!(
            extract_code("rupeezy", &q(&[("code", "c2")])).as_deref(),
            Some("c2")
        );
        assert_eq!(extract_code("rupeezy", &q(&[("request_token", "x")])), None);
        // The redirect may drop `state`: a state-less sign-in is bound to
        // the client id saved on Broker Configuration.
        assert!(!callback_carries_state("rupeezy"));
        assert!(CLIENT_ID_BROKERS.contains(&"rupeezy"));
        assert_eq!(
            configured_account("rupeezy", "app", Some(" RZ1 ")).as_deref(),
            Some("RZ1")
        );
        assert_eq!(configured_account("rupeezy", "app", None), None);
        assert!(login_fields("rupeezy").is_empty());
    }

    #[test]
    fn nuvama_login_url_and_request_id() {
        assert_eq!(auth_type("nuvama"), AuthType::OAuth);
        assert_eq!(sign_in("nuvama"), SignIn::Redirect);
        let u = authorize_url("nuvama", "key 1", "r", "st5").unwrap().url;
        assert_eq!(
            u,
            "https://www.nuvamawealth.com/api-connect/login?api_key=key%201"
        );
        let p = q(&[("request_id", "r9")]);
        assert_eq!(extract_code("nuvama", &p).as_deref(), Some("r9"));
        assert_eq!(
            extract_code("nuvama", &q(&[("requestId", "r2")])).as_deref(),
            Some("r2")
        );
        assert_eq!(
            extract_code("nuvama", &q(&[("reqId", "r3")])).as_deref(),
            Some("r3")
        );
        assert_eq!(extract_code("nuvama", &q(&[("code", "x")])), None);
        assert!(!callback_carries_state("nuvama"));
        assert!(CLIENT_ID_BROKERS.contains(&"nuvama"));
        assert_eq!(
            configured_account("nuvama", "key", Some(" ACC1 ")).as_deref(),
            Some("ACC1")
        );
        assert_eq!(configured_account("nuvama", "key", None), None);
        assert!(login_fields("nuvama").is_empty());
    }

    #[test]
    fn catalogue_has_all_web_brokers() {
        assert_eq!(ALL_BROKERS.len(), 40);
        assert_eq!(auth_type("angel"), AuthType::Form);
        assert_eq!(auth_type("zerodha"), AuthType::OAuth);
    }
}
