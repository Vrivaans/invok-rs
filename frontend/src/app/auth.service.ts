import { Injectable } from '@angular/core';
import { HttpClient } from '@angular/common/http';
import { Observable, BehaviorSubject, of, throwError } from 'rxjs';
import { catchError, finalize, map, shareReplay, tap } from 'rxjs/operators';
import { environment } from '../environments/environment';

export interface AuthStatus {
    setupComplete: boolean;
    locked: boolean;
    lockedUntil?: string;
    failedAttempts: number;
    maxAttempts: number;
    planType?: string;
    emailVerified?: boolean;
    /** When true, the backend requires a verified email before MCP/UI (false in dev profile). */
    emailVerificationRequired?: boolean;
    /** ISO instant: deadline to verify after registration. */
    unverifiedAccountDeadline?: string | null;
    /** Account email for the current session (from /auth/status). */
    email?: string | null;
    testAccount?: boolean;
    sandboxExpiresAt?: string | null;
    executionsUsed?: number | null;
    executionsLimit?: number | null;
    maxProviders?: number | null;
    maxTools?: number | null;
    exportsDisabled?: boolean;
}

export interface QuickTestResponse {
    username: string;
    bridgeToken: string;
    planType: string;
    sandboxExpiresAt: string | null;
    executionsLimit: number;
    maxProviders: number;
    maxTools: number;
    message: string;
}

export interface SetupRequest {
    username?: string;
    email?: string;
    password?: string;
}

export interface LoginRequest {
    username?: string;
    password?: string;
}

export interface TokenStatus {
    exists: boolean;
    maskedToken?: string;
    createdAt?: string;
    lastUsedAt?: string;
}

/** GET /admin/auth/session — valid cookie + same profile shape as /auth/status when logged in. */
export interface AdminAuthSessionResponse {
    valid: boolean;
    profile: AuthStatus | null;
}

@Injectable({
    providedIn: 'root'
})
export class AuthService {
    private apiUrl = `${environment.apiUrl}/admin`;

    // Track if we have a valid admin session
    private _isLoggedIn = new BehaviorSubject<boolean>(false);
    public isLoggedIn$ = this._isLoggedIn.asObservable();

    // Track if the initial setup is complete
    private _isSetupComplete = new BehaviorSubject<boolean>(true); // assume true until checked
    public isSetupComplete$ = this._isSetupComplete.asObservable();

    /** Bridge token returned at register; shown after email verify (same browser session). */
    private pendingBridgeTokenAfterRegister: string | null = null;
    private readonly sandboxTokenStorageKey = 'invok_sandbox_bridge_token';

    /** Cached /auth/status for the current session; invalidated on auth transitions. */
    private authStatusCache: AuthStatus | undefined = undefined;
    private authStatusInflight$: Observable<AuthStatus> | null = null;

    constructor(private http: HttpClient) {
        this.checkSession();
    }

    /** Clears cached auth status so the next load hits the server. */
    invalidateAuthStatus(): void {
        this.authStatusCache = undefined;
        this.authStatusInflight$ = null;
    }

    /**
     * Loads /auth/status once per cache window (shared in-flight request for concurrent callers).
     * @param fresh When true, bypasses cache (use after login, verify, etc.).
     */
    getAuthStatus(fresh = false): Observable<AuthStatus> {
        if (fresh) {
            this.invalidateAuthStatus();
        }
        return this.loadAuthStatus();
    }

    private loadAuthStatus(): Observable<AuthStatus> {
        if (this.authStatusCache !== undefined) {
            return of(this.authStatusCache);
        }
        if (this.authStatusInflight$) {
            return this.authStatusInflight$;
        }
        this.authStatusInflight$ = this.http.get<AuthStatus>(`${this.apiUrl}/auth/status`).pipe(
            tap((status) => {
                this.authStatusCache = status;
                this._isSetupComplete.next(status.setupComplete);
            }),
            catchError((err) => {
                this.authStatusInflight$ = null;
                return throwError(() => err);
            }),
            shareReplay({ bufferSize: 1, refCount: true }),
            finalize(() => {
                this.authStatusInflight$ = null;
            })
        );
        return this.authStatusInflight$;
    }

    register(credentials: SetupRequest): Observable<{ bridgeToken: string, message: string }> {
        return this.http.post<{ bridgeToken: string, message: string }>(`${this.apiUrl}/auth/register`, credentials).pipe(
            tap((res) => {
                this.clearSandboxToken();
                this.invalidateAuthStatus();
                this._isSetupComplete.next(true);
                // The backend automatically logs us in and sets the HttpOnly cookies,
                // so we publish the login state to the app.
                this._isLoggedIn.next(true);
                this.pendingBridgeTokenAfterRegister = res.bridgeToken;
            })
        );
    }

    startQuickTest(): Observable<QuickTestResponse> {
        return this.http.post<QuickTestResponse>(`${this.apiUrl}/auth/quick-test`, {}).pipe(
            tap((res) => {
                this.invalidateAuthStatus();
                this._isSetupComplete.next(true);
                this._isLoggedIn.next(true);
                this.pendingBridgeTokenAfterRegister = null;
                if (typeof sessionStorage !== 'undefined' && res.bridgeToken) {
                    sessionStorage.setItem(this.sandboxTokenStorageKey, res.bridgeToken);
                }
            })
        );
    }

    getSandboxBridgeToken(): string | null {
        if (typeof sessionStorage === 'undefined') {
            return null;
        }
        return sessionStorage.getItem(this.sandboxTokenStorageKey);
    }

    private clearSandboxToken(): void {
        if (typeof sessionStorage !== 'undefined') {
            sessionStorage.removeItem(this.sandboxTokenStorageKey);
        }
    }

    /** After register + verify flow, consume token for the success screen (or null if none). */
    consumePendingBridgeTokenAfterRegister(): string | null {
        const t = this.pendingBridgeTokenAfterRegister;
        this.pendingBridgeTokenAfterRegister = null;
        return t;
    }

    verifyEmail(code: string): Observable<{ success: boolean; message?: string }> {
        return this.http.post<{ success: boolean; message?: string }>(`${this.apiUrl}/auth/verify-email`, { code }).pipe(
            tap(() => this.invalidateAuthStatus())
        );
    }

    resendVerification(): Observable<{ success: boolean; message?: string }> {
        return this.http.post<{ success: boolean; message?: string }>(`${this.apiUrl}/auth/resend-verification`, {});
    }

    /** Validates credentials, opens session, sends a new verification code (resume flow without prior session). */
    requestVerificationEmail(credentials: LoginRequest): Observable<{ success: boolean; message?: string }> {
        return this.http.post<{ success: boolean; message?: string }>(
            `${this.apiUrl}/auth/request-verification-email`, credentials).pipe(
            tap(() => {
                this.invalidateAuthStatus();
                this._isLoggedIn.next(true);
            })
        );
    }

    login(credentials: LoginRequest): Observable<any> {
        return this.http.post<any>(`${this.apiUrl}/auth/login`, credentials).pipe(
            tap(() => {
                this.clearSandboxToken();
                this.invalidateAuthStatus();
                this._isLoggedIn.next(true);
            })
        );
    }

    logout(): Observable<any> {
        return this.http.post<any>(`${this.apiUrl}/auth/logout`, {}).pipe(
            tap(() => {
                this._isLoggedIn.next(false);
                this.pendingBridgeTokenAfterRegister = null;
                this.clearSandboxToken();
                this.invalidateAuthStatus();
            }),
            catchError(() => {
                this._isLoggedIn.next(false);
                this.pendingBridgeTokenAfterRegister = null;
                this.clearSandboxToken();
                this.invalidateAuthStatus();
                return of(null);
            })
        );
    }

    /** Applies login flag + authStatusCache from GET /session (single source for verification flags). */
    private applySessionResponse(res: AdminAuthSessionResponse): void {
        this._isLoggedIn.next(res.valid);
        if (res.valid && res.profile) {
            this.authStatusCache = res.profile;
            this._isSetupComplete.next(res.profile.setupComplete);
            if (!res.profile.testAccount) {
                this.clearSandboxToken();
            }
        } else {
            this.clearSandboxToken();
            this.invalidateAuthStatus();
        }
    }

    /**
     * Loads session + embedded auth profile (emailVerified, etc.) in one request.
     * Use in the route guard and anywhere the server should slide the session cookie.
     */
    fetchSessionForGuard(): Observable<AdminAuthSessionResponse> {
        return this.http.get<AdminAuthSessionResponse>(`${this.apiUrl}/auth/session`).pipe(
            tap((res) => this.applySessionResponse(res)),
            catchError((err) => {
                this._isLoggedIn.next(false);
                this.invalidateAuthStatus();
                return throwError(() => err);
            })
        );
    }

    /** @deprecated Prefer fetchSessionForGuard(); kept for call sites that only need valid:boolean */
    checkSessionGuard(): Observable<boolean> {
        return this.fetchSessionForGuard().pipe(map((s) => s.valid));
    }

    checkSession(): void {
        this.fetchSessionForGuard().subscribe({
            error: () => {
                this._isLoggedIn.next(false);
                this.invalidateAuthStatus();
            }
        });
    }

    getTokenStatus(): Observable<TokenStatus> {
        return this.http.get<TokenStatus>(`${this.apiUrl}/token/status`);
    }

    regenerateToken(): Observable<{ bridgeToken: string, warning: string }> {
        return this.http.post<{ bridgeToken: string, warning: string }>(`${this.apiUrl}/token/regenerate`, {});
    }

    listAccessTokens(): Observable<AccessTokenItem[]> {
        return this.http.get<AccessTokenItem[]>(`${this.apiUrl}/token/list`);
    }

    createAccessToken(payload: CreateAccessTokenPayload): Observable<AccessTokenSecretResponse> {
        return this.http.post<AccessTokenSecretResponse>(`${this.apiUrl}/token`, payload);
    }

    updateAccessToken(id: number, payload: UpdateAccessTokenPayload): Observable<AccessTokenItem> {
        return this.http.put<AccessTokenItem>(`${this.apiUrl}/token/${id}`, payload);
    }

    regenerateAccessTokenById(id: number): Observable<AccessTokenSecretResponse> {
        return this.http.post<AccessTokenSecretResponse>(`${this.apiUrl}/token/${id}/regenerate`, {});
    }

    deleteAccessToken(id: number): Observable<void> {
        return this.http.delete<void>(`${this.apiUrl}/token/${id}`);
    }

    getLlmImportSetting(): Observable<{ allowLlmImport: boolean }> {
        return this.http.get<{ allowLlmImport: boolean }>(`${this.apiUrl}/token/llm-import`);
    }

    updateLlmImportSetting(allowLlmImport: boolean): Observable<{ allowLlmImport: boolean }> {
        return this.http.put<{ allowLlmImport: boolean }>(`${this.apiUrl}/token/llm-import`, { allowLlmImport });
    }
}

export interface AccessTokenItem {
    id: number;
    name: string;
    description: string | null;
    maskedToken: string;
    admin: boolean;
    readOnly: boolean;
    allowedToolCodes: string[];
    createdAt: string;
    lastUsedAt: string | null;
    expiresAt: string | null;
    expired: boolean;
}

export interface CreateAccessTokenPayload {
    name: string;
    description?: string | null;
    admin: boolean;
    readOnly: boolean;
    allowedToolCodes: string[];
    expiresAt?: string | null;
}

export interface UpdateAccessTokenPayload {
    name?: string;
    description?: string | null;
    admin?: boolean;
    readOnly?: boolean;
    allowedToolCodes?: string[];
    expiresAt?: string | null;
    clearExpiration?: boolean;
}

export interface AccessTokenSecretResponse {
    token: AccessTokenItem;
    rawToken: string;
    warning: string;
}
