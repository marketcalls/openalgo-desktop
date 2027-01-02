// Desktop: the live feed closes a socket with this code and reason when its
// sign-in has ended: a replaced API key, or a broker session that started or
// ended (src-tauri/src/feed/server; the web's 1012, openalgo#3041). The browser
// counts it as a clean close. The same code closes a socket that never signed
// in, which connecting again would not help, so the reason is read too.
const SIGN_IN_ENDED_CODE = 4401
const SIGN_IN_ENDED_REASON = 'authentication expired'

/** Whether the feed closed the socket to have it sign in again. */
export function mustSignInAgain(event: CloseEvent): boolean {
  return event.code === SIGN_IN_ENDED_CODE && event.reason === SIGN_IN_ENDED_REASON
}
