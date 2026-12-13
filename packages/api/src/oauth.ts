/**
 * Signing in to a web service with OAuth 2.0. The app runs the authorization code flow with
 * PKCE: it opens the provider's sign-in page in the browser, receives the answer on a
 * loopback address (`http://127.0.0.1:<port>/oauth/callback`, which most providers accept
 * for apps without a client secret), trades the code for tokens and keeps them in the
 * system's keychain. Needs the `oauth` capability for the provider's host.
 */

import { callAsync } from "./bridge";

/** How to sign in to a provider. */
export interface OAuthClientOptions {
  /** The provider's host as `capabilities.oauth` lists it, such as `"github.com"`. */
  provider: string;
  /** The sign-in page; on the provider's host or below it, over https. */
  authorizeUrl: string;
  /** Where codes become tokens; on the provider's host or below it, over https. */
  tokenUrl: string;
  /** The plugin's client ID at the provider, registered for a loopback redirect. */
  clientId: string;
  /** Scopes, separated by spaces or as a list. */
  scope?: string | string[];
  /** More parameters for the sign-in page, such as `{ prompt: "consent" }`. */
  extraParameters?: Record<string, string>;
}

/** Tokens of a sign-in. */
export interface OAuthTokens {
  accessToken: string;
  refreshToken: string | null;
  /** When the access token expires, in seconds since the Unix epoch; `null` if it does not say. */
  expiresAt: number | null;
  scope: string | null;
  tokenType: string | null;
  idToken: string | null;
}

/**
 * Signs in to one provider and keeps the tokens.
 *
 * ```ts
 * const github = new OAuthClient({
 *   provider: "github.com",
 *   authorizeUrl: "https://github.com/login/oauth/authorize",
 *   tokenUrl: "https://github.com/login/oauth/access_token",
 *   clientId: "Iv1.0123456789abcdef",
 *   scope: "repo",
 * });
 * const token = await github.accessToken(); // signs in the first time
 * ```
 */
export class OAuthClient {
  readonly #client: Record<string, unknown>;

  constructor(options: OAuthClientOptions) {
    this.#client = {
      provider: options.provider,
      authorizeUrl: options.authorizeUrl,
      tokenUrl: options.tokenUrl,
      clientId: options.clientId,
      scope: Array.isArray(options.scope) ? options.scope.join(" ") : (options.scope ?? null),
      params: options.extraParameters ?? {},
    };
  }

  /**
   * The stored tokens, refreshed on the way when they expired and can be; `null` when the
   * user has not signed in (or the provider refused the refresh). Never opens the browser,
   * so background commands and widgets can call it.
   */
  async tokens(): Promise<OAuthTokens | null> {
    return (await callAsync("oauth.tokens", { client: this.#client })) as OAuthTokens | null;
  }

  /**
   * Opens the provider's sign-in page and resolves with the new tokens once the user signed
   * in (within five minutes). Only commands the user started can sign in.
   */
  async authorize(): Promise<OAuthTokens> {
    return (await callAsync("oauth.authorize", { client: this.#client })) as OAuthTokens;
  }

  /** Trades the refresh token for new tokens now. */
  async refresh(): Promise<OAuthTokens> {
    return (await callAsync("oauth.refresh", { client: this.#client })) as OAuthTokens;
  }

  /** An access token: the stored one, refreshed if needed, or a new sign-in. */
  async accessToken(): Promise<string> {
    const stored = await this.tokens();
    return (stored ?? (await this.authorize())).accessToken;
  }

  /** Forgets the tokens. The provider may still list the app as signed in. */
  async signOut(): Promise<void> {
    await callAsync("oauth.signOut", { client: this.#client });
  }
}
