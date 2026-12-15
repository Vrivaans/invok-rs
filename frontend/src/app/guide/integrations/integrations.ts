import { CommonModule, JsonPipe } from '@angular/common';
import { Component, OnDestroy, OnInit, inject } from '@angular/core';
import { TranslateModule, TranslateService } from '@ngx-translate/core';
import { Subscription } from 'rxjs';
import { ApiService, InvokGuideResponse } from '../../api.service';

@Component({
  selector: 'app-integrations-guide',
  standalone: true,
  imports: [CommonModule, TranslateModule, JsonPipe],
  templateUrl: './integrations.html',
  styleUrl: './integrations.scss'
})
export class IntegrationsGuideComponent implements OnInit, OnDestroy {
  private readonly apiService = inject(ApiService);
  private readonly translate = inject(TranslateService);
  private langSub?: Subscription;

  loading = true;
  error = '';
  guide: InvokGuideResponse | null = null;

  ngOnInit(): void {
    this.loadGuide(this.translate.currentLang || 'es');
    this.langSub = this.translate.onLangChange.subscribe((event) => {
      this.loadGuide(event.lang);
    });
  }

  ngOnDestroy(): void {
    this.langSub?.unsubscribe();
  }

  private loadGuide(lang: string): void {
    this.loading = true;
    this.error = '';
    this.apiService.getInvokGuide(lang).subscribe({
      next: (res) => {
        this.guide = res;
        this.loading = false;
      },
      error: () => {
        this.error = 'GUIDE.DOCS.LOAD_ERROR';
        this.loading = false;
      }
    });
  }

  asList(value: unknown): string[] {
    return Array.isArray(value) ? value as string[] : [];
  }

  advancedCase(key: string): string[] {
    const advanced = this.guide?.['advanced_cases'];
    if (!advanced || typeof advanced !== 'object') return [];
    const value = (advanced as Record<string, unknown>)[key];
    return this.asList(value);
  }
}
