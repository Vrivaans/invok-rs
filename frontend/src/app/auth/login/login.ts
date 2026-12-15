import { Component } from '@angular/core';
import { CommonModule } from '@angular/common';
import { FormsModule } from '@angular/forms';
import { Router, RouterLink } from '@angular/router';
import { AuthService } from '../../auth.service';
import { LanguageService } from '../../language.service';
import { TranslateModule, TranslateService } from '@ngx-translate/core';

@Component({
  selector: 'app-login',
  standalone: true,
  imports: [CommonModule, FormsModule, RouterLink, TranslateModule],
  templateUrl: './login.html',
  styleUrls: ['./login.scss']
})
export class LoginComponent {
  username = '';
  password = '';

  error = '';
  loading = false;
  quickTestLoading = false;
  /** Separate from login so labels stay correct when sending a verification code */
  sendCodeLoading = false;
  showPassword = false;

  locked = false;
  retryAfter = '';
  attemptsRemaining = -1;

  constructor(
    private authService: AuthService,
    private router: Router,
    public languageService: LanguageService,
    private translate: TranslateService
  ) { }

  isLang(code: 'en' | 'es'): boolean {
    return this.languageService.getCurrentLang() === code;
  }

  selectLang(code: 'en' | 'es'): void {
    this.languageService.setLanguage(code);
  }

  startQuickTest(): void {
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

  /** Resume verification: new code + session, then continue on the register/verify screen */
  requestVerificationEmail() {
    this.error = '';
    if (!this.username.trim() || !this.password) {
      this.error = 'Username and password are required';
      return;
    }
    this.sendCodeLoading = true;
    this.authService.requestVerificationEmail({ username: this.username, password: this.password }).subscribe({
      next: () => {
        this.sendCodeLoading = false;
        this.router.navigate(['/auth/verify-email']);
      },
      error: (err) => {
        this.sendCodeLoading = false;
        if (err.status === 429) {
          this.error = err.error?.message || 'Too many attempts. Try again later.';
          if (err.error?.retryAfter) {
            const date = new Date(err.error.retryAfter);
            this.retryAfter = date.toLocaleTimeString();
            this.locked = true;
          }
        } else if (err.status === 401) {
          this.error = err.error?.message || 'Invalid credentials.';
          if (err.error?.attemptsRemaining !== undefined) {
            this.attemptsRemaining = err.error.attemptsRemaining;
          }
        } else if (err.status === 410) {
          this.error = err.error?.message || 'The verification period has expired. Please register again.';
        } else if (err.status === 400) {
          this.error = err.error?.error || err.error?.message || 'Request failed.';
        } else {
          this.error = 'Request failed.';
        }
      }
    });
  }

  onSubmit() {
    this.error = '';

    if (!this.username.trim() || !this.password) {
      this.error = 'Username and password are required';
      return;
    }

    this.loading = true;
    this.authService.login({ username: this.username, password: this.password }).subscribe({
      next: (res: any) => {
        this.loading = false;
        if (res.firstLogin) {
          localStorage.setItem('firstLogin', 'true');
        } else {
          localStorage.removeItem('firstLogin');
        }
        this.authService.getAuthStatus().subscribe(s => {
          if (s.emailVerificationRequired && !s.emailVerified) {
            this.router.navigate(['/auth/verify-email']);
          } else {
            this.router.navigate(['/token']);
          }
        });
      },
      error: (err) => {
        this.loading = false;
        if (err.status === 429) {
          this.locked = true;
          this.error = 'Account is locked due to too many failed attempts.';
          if (err.error?.retryAfter) {
            const date = new Date(err.error.retryAfter);
            this.retryAfter = date.toLocaleTimeString();
          }
        } else if (err.status === 401) {
          this.error = 'Invalid credentials.';
          if (err.error?.attemptsRemaining !== undefined) {
            this.attemptsRemaining = err.error.attemptsRemaining;
          }
        } else if (err.status === 410) {
          this.error = err.error?.message || 'The verification period has expired. Please register again.';
        } else {
          this.error = 'Login failed.';
        }
      }
    });
  }
}
