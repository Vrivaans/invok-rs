import { Component, OnInit } from '@angular/core';
import { CommonModule } from '@angular/common';
import { FormsModule } from '@angular/forms';
import { Router, RouterLink } from '@angular/router';
import { AuthService } from '../../auth.service';
import { TranslateModule, TranslateService } from '@ngx-translate/core';
import { of } from 'rxjs';
import { switchMap } from 'rxjs/operators';

/** Registration: form → Invok Token card (email verification happens on /auth/verify-email when required). */
@Component({
  selector: 'app-setup',
  standalone: true,
  imports: [CommonModule, FormsModule, RouterLink, TranslateModule],
  templateUrl: './setup.html',
  styleUrls: ['./setup.scss']
})
export class SetupComponent implements OnInit {
  username = '';
  email = '';
  password = '';
  confirmPassword = '';

  error = '';
  loading = false;
  quickTestLoading = false;
  showPassword = false;
  showConfirmPassword = false;

  /** 'loading' until session known, then form | token */
  phase: 'loading' | 'form' | 'token' = 'loading';

  bridgeToken = '';
  serverMessage = '';
  copied = false;

  constructor(
    private readonly authService: AuthService,
    private readonly router: Router,
    private readonly translate: TranslateService
  ) { }

  ngOnInit(): void {
    this.authService.checkSessionGuard().pipe(
      switchMap(sessionOk => (sessionOk ? this.authService.getAuthStatus() : of(null)))
    ).subscribe({
      next: (status) => {
        if (!status) {
          this.phase = 'form';
          return;
        }
        if (status.emailVerificationRequired && !status.emailVerified) {
          void this.router.navigate(['/auth/verify-email']);
          return;
        }
        this.phase = 'form';
      },
      error: () => {
        this.phase = 'form';
      }
    });
  }

  onSubmit() {
    this.error = '';

    if (!this.username.trim()) {
      this.error = 'Username is required';
      return;
    }

    if (!this.email.trim()) {
      this.error = 'Email is required';
      return;
    }

    if (this.password.length < 8) {
      this.error = 'Password must be at least 8 characters';
      return;
    }

    if (this.password !== this.confirmPassword) {
      this.error = 'Passwords do not match';
      return;
    }

    this.loading = true;
    this.authService.register({ username: this.username, email: this.email, password: this.password }).subscribe({
      next: (res) => {
        this.serverMessage = res.message;
        this.authService.getAuthStatus().subscribe({
          next: (status) => {
            this.loading = false;
            if (status.emailVerificationRequired && !status.emailVerified) {
              void this.router.navigate(['/auth/verify-email']);
            } else {
              const tok = this.authService.consumePendingBridgeTokenAfterRegister();
              this.bridgeToken = tok || '';
              this.phase = 'token';
            }
          },
          error: () => {
            this.loading = false;
            const tok = this.authService.consumePendingBridgeTokenAfterRegister();
            this.bridgeToken = tok || '';
            this.phase = 'token';
          }
        });
      },
      error: (err) => {
        this.error = err.error?.message || err.error?.error || 'Registration failed';
        this.loading = false;
      }
    });
  }

  async copyToken() {
    if (!this.bridgeToken) {
      return;
    }

    const copiedOk = await this.copyToClipboard(this.bridgeToken);
    if (copiedOk) {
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

  finishSetup() {
    this.router.navigate(['/home']);
  }

  startQuickTest() {
    this.error = '';
    this.quickTestLoading = true;
    this.authService.startQuickTest().subscribe({
      next: () => {
        this.quickTestLoading = false;
        void this.router.navigate(['/home']);
      },
      error: (err) => {
        this.quickTestLoading = false;
        this.error = err.error?.message || this.translate.instant('AUTH.QUICK_TEST_ERROR');
      }
    });
  }
}
