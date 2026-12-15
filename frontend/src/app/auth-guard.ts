import { inject } from '@angular/core';
import { Router, CanActivateFn } from '@angular/router';
import { AuthService, AuthStatus } from './auth.service';
import { map, retry, catchError } from 'rxjs/operators';
import { of } from 'rxjs';

/** Normalizes URL for comparisons (no query string). */
function pathOnly(url: string): string {
  const q = url.indexOf('?');
  return q >= 0 ? url.slice(0, q) : url;
}

function isPublicAuthPath(path: string): boolean {
  return path === '/auth/login' || path === '/auth/register';
}

function isVerificationShellPath(path: string): boolean {
  return path === '/auth/verify-email';
}

export const authGuard: CanActivateFn = (route, state) => {
  const authService = inject(AuthService);
  const router = inject(Router);
  const path = pathOnly(state.url);

  return authService.fetchSessionForGuard().pipe(
    retry({ count: 1, delay: 150 }),
    map((session) => {
      if (!session.valid) {
        if (!isPublicAuthPath(path)) {
          return router.createUrlTree(['/auth/login']);
        }
        return true;
      }

      const status = session.profile as AuthStatus | null | undefined;
      if (!status) {
        return router.createUrlTree(['/auth/login']);
      }

      const verificationGateActive =
        !!status.emailVerificationRequired && status.emailVerified !== true;

      if (
        path === '/auth/verify-email' &&
        (!status.emailVerificationRequired || status.emailVerified === true)
      ) {
        return router.createUrlTree(['/home']);
      }

      if (verificationGateActive) {
        if (isVerificationShellPath(path)) {
          return true;
        }
        return router.createUrlTree(['/auth/verify-email']);
      }

      if (isPublicAuthPath(path)) {
        return router.createUrlTree(['/home']);
      }
      return true;
    }),
    catchError(() => of(router.createUrlTree(['/auth/login'])))
  );
};
