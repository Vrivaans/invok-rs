import { Injectable, inject } from '@angular/core';
import { BehaviorSubject, Subscription, interval, EMPTY } from 'rxjs';
import { catchError, switchMap, takeWhile, tap } from 'rxjs/operators';
import { ApiService } from './api.service';

/**
 * Mantiene el conteo de ejecuciones MCP (navbar 🟠/🟢). Si aún es 0,
 * hace polling corto hasta la primera ejecución y luego deja de consultar.
 */
@Injectable({
    providedIn: 'root'
})
export class ConnectivityStatusService {
    private readonly apiService = inject(ApiService);

    private readonly countSubject = new BehaviorSubject<number>(0);
    readonly connectivityCount$ = this.countSubject.asObservable();

    private pollSub?: Subscription;

    /** Una petición inmediata; si count es 0, encuesta cada 4s hasta la primera ejecución. */
    startWatching(): void {
        this.stopPolling();
        this.apiService.getConnectivityStatus().pipe(
            tap((res) => {
                this.countSubject.next(res.count);
                if (res.count === 0) {
                    this.startPolling();
                }
            }),
            catchError((err) => {
                // Just after login, the first request can race the session cookie commit.
                // Treat 401 as transient and keep polling silently.
                if (err?.status !== 401) {
                    console.error('Error fetching connectivity status', err);
                }
                this.startPolling();
                return EMPTY;
            })
        ).subscribe();
    }

    private startPolling(): void {
        this.pollSub = interval(4000).pipe(
            switchMap(() =>
                this.apiService.getConnectivityStatus().pipe(
                    catchError(() => EMPTY)
                )
            ),
            tap((res) => this.countSubject.next(res.count)),
            takeWhile((res) => res.count === 0, true)
        ).subscribe({
            complete: () => {
                this.stopPolling();
            }
        });
    }

    stopPolling(): void {
        this.pollSub?.unsubscribe();
        this.pollSub = undefined;
    }

    reset(): void {
        this.stopPolling();
        this.countSubject.next(0);
    }
}
