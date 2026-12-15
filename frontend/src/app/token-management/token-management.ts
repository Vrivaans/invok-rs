import { Component, OnInit } from '@angular/core';
import { CommonModule } from '@angular/common';
import { FormsModule } from '@angular/forms';
import { Router } from '@angular/router';
import { TranslateModule, TranslateService } from '@ngx-translate/core';
import { AuthService, AccessTokenItem } from '../auth.service';
import { ApiService, ApiTool } from '../api.service';

@Component({
  selector: 'app-token-management',
  standalone: true,
  imports: [CommonModule, FormsModule, TranslateModule],
  templateUrl: './token-management.html',
  styleUrls: ['./token-management.scss']
})
export class TokenManagementComponent implements OnInit {

  tokens: AccessTokenItem[] = [];
  availableTools: ApiTool[] = [];

  loading = true;
  saving = false;
  error = '';

  // One-time secret banner after create or regenerate
  revealedToken = '';
  revealedTokenName = '';
  warning = '';
  copied = false;

  // Create / Edit modal state
  showModal = false;
  editingTokenId: number | null = null;
  formName = '';
  formDescription = '';
  formAdmin = false;
  formReadOnly = true;
  formAllowedToolCodes: Set<string> = new Set();
  formExpirationMode: 'never' | '30d' | '90d' | '365d' | 'custom' = 'never';
  formCustomExpiresAt = '';
  expirationError = '';

  // Confirmations
  confirmRegenerateToken: AccessTokenItem | null = null;
  confirmDeleteToken: AccessTokenItem | null = null;

  // Account-level LLM import gating (invok_import_recipe)
  allowLlmImport = false;
  llmImportLoading = true;
  llmImportSaving = false;
  showLlmImportConfirm = false;
  llmImportRiskAccepted = false;

  constructor(
    private readonly authService: AuthService,
    private readonly apiService: ApiService,
    private readonly router: Router,
    private readonly translate: TranslateService
  ) { }

  ngOnInit(): void {
    this.loadTokens();
    this.loadAvailableTools();
    this.loadLlmImportSetting();
  }

  loadLlmImportSetting(): void {
    this.llmImportLoading = true;
    this.authService.getLlmImportSetting().subscribe({
      next: (res) => {
        this.allowLlmImport = Boolean(res?.allowLlmImport);
        this.llmImportLoading = false;
      },
      error: () => {
        this.allowLlmImport = false;
        this.llmImportLoading = false;
      }
    });
  }

  requestEnableLlmImport(): void {
    this.llmImportRiskAccepted = false;
    this.showLlmImportConfirm = true;
    this.error = '';
  }

  cancelLlmImportConfirm(): void {
    this.showLlmImportConfirm = false;
    this.llmImportRiskAccepted = false;
  }

  confirmEnableLlmImport(): void {
    if (!this.llmImportRiskAccepted || this.llmImportSaving) {
      return;
    }
    this.llmImportSaving = true;
    this.error = '';
    this.authService.updateLlmImportSetting(true).subscribe({
      next: (res) => {
        this.allowLlmImport = Boolean(res?.allowLlmImport);
        this.llmImportSaving = false;
        this.showLlmImportConfirm = false;
        this.llmImportRiskAccepted = false;
      },
      error: (err) => {
        this.llmImportSaving = false;
        this.error = err?.error?.message || this.translate.instant('TOKEN_MANAGEMENT.LLM_IMPORT.SAVE_FAILED');
      }
    });
  }

  disableLlmImport(): void {
    if (this.llmImportSaving) {
      return;
    }
    this.llmImportSaving = true;
    this.error = '';
    this.authService.updateLlmImportSetting(false).subscribe({
      next: (res) => {
        this.allowLlmImport = Boolean(res?.allowLlmImport);
        this.llmImportSaving = false;
        this.showLlmImportConfirm = false;
        this.llmImportRiskAccepted = false;
      },
      error: (err) => {
        this.llmImportSaving = false;
        this.error = err?.error?.message || this.translate.instant('TOKEN_MANAGEMENT.LLM_IMPORT.SAVE_FAILED');
      }
    });
  }

  loadTokens(): void {
    this.loading = true;
    this.error = '';
    this.authService.listAccessTokens().subscribe({
      next: (items) => {
        this.tokens = items;
        this.loading = false;
      },
      error: (err) => {
        this.loading = false;
        if (err.status === 401) {
          this.router.navigate(['/auth/login']);
        } else {
          this.error = this.translate.instant('TOKEN_MANAGEMENT.ERRORS.LOAD_FAILED');
        }
      }
    });
  }

  loadAvailableTools(): void {
    this.apiService.getStoredTools().subscribe({
      next: (tools) => {
        this.availableTools = tools ?? [];
      },
      error: () => {
        this.availableTools = [];
      }
    });
  }

  openCreateModal(): void {
    this.editingTokenId = null;
    this.formName = '';
    this.formDescription = '';
    this.formAdmin = false;
    this.formReadOnly = true;
    this.formAllowedToolCodes = new Set();
    this.formExpirationMode = 'never';
    this.formCustomExpiresAt = '';
    this.expirationError = '';
    this.error = '';
    this.showModal = true;
  }

  openEditModal(token: AccessTokenItem): void {
    this.editingTokenId = token.id;
    this.formName = token.name;
    this.formDescription = token.description ?? '';
    this.formAdmin = token.admin;
    this.formReadOnly = token.readOnly;
    this.formAllowedToolCodes = new Set(token.allowedToolCodes ?? []);
    if (token.expiresAt) {
      this.formExpirationMode = 'custom';
      this.formCustomExpiresAt = this.toLocalDateTimeInput(token.expiresAt);
    } else {
      this.formExpirationMode = 'never';
      this.formCustomExpiresAt = '';
    }
    this.expirationError = '';
    this.error = '';
    this.showModal = true;
  }

  get minExpirationInput(): string {
    const d = new Date(Date.now() + 60_000);
    return this.formatLocalDateTimeInput(d);
  }

  isExpiringSoon(token: AccessTokenItem): boolean {
    if (token.expired || !token.expiresAt) {
      return false;
    }
    const expiresMs = new Date(token.expiresAt).getTime();
    const sevenDaysMs = 7 * 86_400_000;
    return expiresMs > Date.now() && (expiresMs - Date.now()) <= sevenDaysMs;
  }

  private toLocalDateTimeInput(iso: string): string {
    const parsed = new Date(iso);
    if (Number.isNaN(parsed.getTime())) {
      return '';
    }
    return this.formatLocalDateTimeInput(parsed);
  }

  private formatLocalDateTimeInput(date: Date): string {
    const pad = (n: number) => String(n).padStart(2, '0');
    return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}T${pad(date.getHours())}:${pad(date.getMinutes())}`;
  }

  private resolveExpirationInput(): { expiresAt: string | null; clearExpiration: boolean } | null {
    this.expirationError = '';
    if (this.formExpirationMode === 'never') {
      return { expiresAt: null, clearExpiration: true };
    }
    if (this.formExpirationMode === '30d' || this.formExpirationMode === '90d' || this.formExpirationMode === '365d') {
      const days = this.formExpirationMode === '30d' ? 30 : this.formExpirationMode === '90d' ? 90 : 365;
      return { expiresAt: new Date(Date.now() + days * 86_400_000).toISOString(), clearExpiration: false };
    }
    if (!this.formCustomExpiresAt) {
      this.expirationError = this.translate.instant('TOKEN_MANAGEMENT.ERRORS.EXPIRATION_REQUIRED');
      return null;
    }
    const parsed = new Date(this.formCustomExpiresAt);
    if (Number.isNaN(parsed.getTime()) || parsed.getTime() <= Date.now()) {
      this.expirationError = this.translate.instant('TOKEN_MANAGEMENT.ERRORS.EXPIRATION_FUTURE');
      return null;
    }
    return { expiresAt: parsed.toISOString(), clearExpiration: false };
  }

  closeModal(): void {
    this.showModal = false;
    this.editingTokenId = null;
  }

  toggleToolSelection(code: string, checked: boolean): void {
    if (checked) {
      this.formAllowedToolCodes.add(code);
    } else {
      this.formAllowedToolCodes.delete(code);
    }
  }

  saveToken(): void {
    const trimmedName = this.formName.trim();
    if (!trimmedName) {
      this.error = this.translate.instant('TOKEN_MANAGEMENT.ERRORS.NAME_REQUIRED');
      return;
    }

    const expiration = this.resolveExpirationInput();
    if (!expiration) {
      return;
    }

    this.saving = true;
    this.error = '';
    const allowedCodes = this.formAdmin ? [] : Array.from(this.formAllowedToolCodes);

    if (this.editingTokenId === null) {
      this.authService.createAccessToken({
        name: trimmedName,
        description: this.formDescription.trim() || null,
        admin: this.formAdmin,
        readOnly: this.formAdmin ? false : this.formReadOnly,
        allowedToolCodes: allowedCodes,
        expiresAt: expiration.expiresAt
      }).subscribe({
        next: (res) => {
          this.saving = false;
          this.showModal = false;
          this.revealedToken = res.rawToken;
          this.revealedTokenName = res.token.name;
          this.warning = res.warning;
          this.loadTokens();
        },
        error: (err) => {
          this.saving = false;
          this.error = err?.error?.message || this.translate.instant('TOKEN_MANAGEMENT.ERRORS.CREATE_FAILED');
        }
      });
    } else {
      this.authService.updateAccessToken(this.editingTokenId, {
        name: trimmedName,
        description: this.formDescription.trim() || null,
        admin: this.formAdmin,
        readOnly: this.formAdmin ? false : this.formReadOnly,
        allowedToolCodes: allowedCodes,
        expiresAt: expiration.expiresAt,
        clearExpiration: expiration.clearExpiration
      }).subscribe({
        next: () => {
          this.saving = false;
          this.showModal = false;
          this.loadTokens();
        },
        error: (err) => {
          this.saving = false;
          this.error = err?.error?.message || this.translate.instant('TOKEN_MANAGEMENT.ERRORS.UPDATE_FAILED');
        }
      });
    }
  }

  askRegenerate(token: AccessTokenItem): void {
    this.confirmDeleteToken = null;
    this.confirmRegenerateToken = token;
    this.revealedToken = '';
  }

  cancelRegenerate(): void {
    this.confirmRegenerateToken = null;
  }

  doRegenerate(): void {
    if (!this.confirmRegenerateToken) {
      return;
    }
    const target = this.confirmRegenerateToken;
    this.loading = true;
    this.authService.regenerateAccessTokenById(target.id).subscribe({
      next: (res) => {
        this.confirmRegenerateToken = null;
        this.revealedToken = res.rawToken;
        this.revealedTokenName = res.token.name;
        this.warning = res.warning;
        this.loadTokens();
      },
      error: () => {
        this.loading = false;
        this.error = this.translate.instant('TOKEN_MANAGEMENT.ERRORS.REGENERATE_FAILED');
      }
    });
  }

  askDelete(token: AccessTokenItem): void {
    this.confirmRegenerateToken = null;
    this.confirmDeleteToken = token;
  }

  cancelDelete(): void {
    this.confirmDeleteToken = null;
  }

  doDelete(): void {
    if (!this.confirmDeleteToken) {
      return;
    }
    const target = this.confirmDeleteToken;
    this.loading = true;
    this.authService.deleteAccessToken(target.id).subscribe({
      next: () => {
        this.confirmDeleteToken = null;
        this.loadTokens();
      },
      error: () => {
        this.loading = false;
        this.error = this.translate.instant('TOKEN_MANAGEMENT.ERRORS.DELETE_FAILED');
      }
    });
  }

  dismissRevealedToken(): void {
    this.revealedToken = '';
    this.revealedTokenName = '';
    this.warning = '';
    this.copied = false;
  }

  async copyToken(): Promise<void> {
    if (!this.revealedToken) {
      return;
    }
    const ok = await this.copyToClipboard(this.revealedToken);
    if (ok) {
      this.copied = true;
      setTimeout(() => this.copied = false, 2000);
    }
  }

  private async copyToClipboard(value: string): Promise<boolean> {
    try {
      if (typeof navigator !== 'undefined' && navigator.clipboard?.writeText) {
        await navigator.clipboard.writeText(value);
        return true;
      }
    } catch {
      // Fallback below
    }

    try {
      if (typeof document === 'undefined') {
        return false;
      }
      const textarea = document.createElement('textarea');
      textarea.value = value;
      textarea.setAttribute('readonly', '');
      textarea.style.position = 'fixed';
      textarea.style.opacity = '0';
      textarea.style.pointerEvents = 'none';
      document.body.appendChild(textarea);
      textarea.focus();
      textarea.select();
      const ok = (document as any).execCommand('copy') as boolean;
      textarea.remove();
      return ok;
    } catch {
      return false;
    }
  }

  logout(): void {
    this.authService.logout().subscribe({
      next: () => {
        this.router.navigate(['/auth/login']);
      },
      error: () => {
        this.router.navigate(['/auth/login']);
      }
    });
  }
}
