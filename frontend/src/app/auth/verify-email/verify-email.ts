import { Component, OnInit } from '@angular/core';
import { CommonModule } from '@angular/common';
import { FormsModule } from '@angular/forms';
import { Router } from '@angular/router';
import { AuthService, AuthStatus } from '../../auth.service';
import { TranslateModule } from '@ngx-translate/core';

@Component({
  selector: 'app-verify-email',
  standalone: true,
  imports: [CommonModule, FormsModule, TranslateModule],
  templateUrl: './verify-email.html',
  styleUrls: ['../setup/setup.scss', './verify-email.scss']
})
export class VerifyEmailComponent implements OnInit {
  phase: 'loading' | 'verify' | 'token' = 'loading';

  authStatus: AuthStatus | null = null;
  verificationCode = '';
  verifyError = '';
  verifyLoading = false;
  resendLoading = false;

  bridgeToken = '';
  serverMessage = '';
  copied = false;

  constructor(
    private readonly authService: AuthService,
    private readonly router: Router
  ) {}

  ngOnInit(): void {
    this.authService.checkSessionGuard().subscribe((sessionOk) => {
      if (!sessionOk) {
        void this.router.navigate(['/auth/login']);
        return;
      }
      this.authService.getAuthStatus().subscribe({
        next: (status) => {
          this.authStatus = status;
          if (!status.emailVerificationRequired || status.emailVerified) {
            void this.router.navigate(['/home']);
            return;
          }
          this.phase = 'verify';
        },
        error: () => {
          void this.router.navigate(['/auth/login']);
        }
      });
    });
  }

  submitVerification(): void {
    this.verifyError = '';
    const code = this.verificationCode.trim();
    if (!code) {
      this.verifyError = 'Code is required';
      return;
    }

    this.verifyLoading = true;
    this.authService.verifyEmail(code).subscribe({
      next: () => {
        this.verifyLoading = false;
        this.verificationCode = '';
        const pending = this.authService.consumePendingBridgeTokenAfterRegister();
        if (pending) {
          this.bridgeToken = pending;
          this.serverMessage = '';
          this.phase = 'token';
        } else {
          void this.router.navigate(['/token']);
        }
      },
      error: (err) => {
        this.verifyLoading = false;
        this.verifyError =
          err.error?.message || err.error?.error || 'Verification failed';
      }
    });
  }

  resendCode(): void {
    this.verifyError = '';
    this.resendLoading = true;
    this.authService.resendVerification().subscribe({
      next: () => {
        this.resendLoading = false;
      },
      error: (err) => {
        this.resendLoading = false;
        this.verifyError =
          err.error?.message || err.error?.error || 'Could not resend code';
      }
    });
  }

  logout(): void {
    this.authService.logout().subscribe(() => {
      void this.router.navigate(['/auth/login']);
    });
  }

  async copyToken(): Promise<void> {
    if (!this.bridgeToken) {
      return;
    }
    try {
      if (typeof navigator !== 'undefined' && navigator.clipboard?.writeText) {
        await navigator.clipboard.writeText(this.bridgeToken);
        this.copied = true;
        setTimeout(() => (this.copied = false), 2000);
      }
    } catch {
      // ignore
    }
  }

  finishToDashboard(): void {
    void this.router.navigate(['/home']);
  }
}
