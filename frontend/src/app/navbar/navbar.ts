import { Component, OnInit, inject, DestroyRef } from '@angular/core';
import { takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { NavigationEnd, Router, RouterLink, RouterLinkActive } from '@angular/router';
import { distinctUntilChanged, filter, take } from 'rxjs/operators';
import { CommonModule } from '@angular/common';
import { TranslateModule } from '@ngx-translate/core';
import { LanguageService } from '../language.service';
import { AuthService } from '../auth.service';
import { ConnectivityStatusService } from '../connectivity-status.service';

@Component({
    selector: 'app-navbar',
    standalone: true,
    imports: [CommonModule, RouterLink, RouterLinkActive, TranslateModule],
    templateUrl: './navbar.html',
    styleUrl: './navbar.scss'
})
export class NavbarComponent implements OnInit {
    private readonly authService = inject(AuthService);
    private readonly router = inject(Router);
    private readonly destroyRef = inject(DestroyRef);
    private readonly connectivityStatus = inject(ConnectivityStatusService);
    /** When false, main nav (home/tools/…) is hidden — auth shell only. */
    showMainNavbar = true;
    readonly isLoggedIn$ = this.authService.isLoggedIn$;
    readonly connectivityCount$ = this.connectivityStatus.connectivityCount$;

    constructor(public languageService: LanguageService) { }

    ngOnInit() {
        this.refreshShellRoute();
        this.router.events
            .pipe(filter((e): e is NavigationEnd => e instanceof NavigationEnd))
            .subscribe(() => this.refreshShellRoute());

        this.authService.isLoggedIn$.pipe(
            distinctUntilChanged(),
            takeUntilDestroyed(this.destroyRef)
        ).subscribe((loggedIn) => {
            if (loggedIn) {
                // Confirm the server-side session is already available before
                // hitting protected status endpoints.
                this.authService.checkSessionGuard().pipe(take(1)).subscribe((valid) => {
                    if (valid) {
                        this.connectivityStatus.startWatching();
                    } else {
                        this.connectivityStatus.reset();
                    }
                });
            } else {
                this.connectivityStatus.reset();
            }
        });
    }

    get currentLang(): string {
        return this.languageService.getCurrentLang().toUpperCase();
    }

    toggleLanguage(): void {
        this.languageService.toggleLanguage();
    }

    private refreshShellRoute(): void {
        const url = this.router.url.split(/[?#]/, 1)[0];
        this.showMainNavbar = !(
            url === '/' ||
            url === '/presentation' ||
            url.startsWith('/presentation/') ||
            url === '/landing' ||
            url.startsWith('/landing/') ||
            url === '/auth/login' ||
            url.startsWith('/auth/login/') ||
            url === '/auth/register' ||
            url.startsWith('/auth/register/') ||
            url === '/auth/verify-email' ||
            url.startsWith('/auth/verify-email/')
        );
    }

    logout(): void {
        this.authService.logout().subscribe(() => {
            void this.router.navigate(['/auth/login']);
        });
    }
}
