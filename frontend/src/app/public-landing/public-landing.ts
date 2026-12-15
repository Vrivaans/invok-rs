import { CommonModule, isPlatformBrowser } from '@angular/common';
import {
  AfterViewInit,
  Component,
  ElementRef,
  HostListener,
  Inject,
  OnDestroy,
  OnInit,
  PLATFORM_ID
} from '@angular/core';
import { Router, RouterLink } from '@angular/router';
import { TranslateModule, TranslateService } from '@ngx-translate/core';
import { AuthService } from '../auth.service';
import { LanguageService } from '../language.service';
import {
  HERO_OUTPUTS,
  HeroOutput,
  TOON_SAMPLES,
  ToonSample,
  USE_CASE_COMBOS,
  UseCaseCombo
} from './landing-data';
import { estimateTokens, sanitizeToolResponse } from './toon-serializer';

interface LandingStat {
  target: number;
  prefix: string;
  suffix: string;
  labelKey: string;
}

interface ToonComparison {
  json: string;
  toon: string;
  jsonChars: number;
  toonChars: number;
  jsonTokens: number;
  toonTokens: number;
  savingPct: number;
}

interface BentoCard {
  key: string;
  icon: string;
  size: 'wide' | 'tall' | 'normal';
  tags: string[];
}

interface ProofVideo {
  id: string;
  titleKey: string;
}

@Component({
  selector: 'app-public-landing',
  standalone: true,
  imports: [CommonModule, RouterLink, TranslateModule],
  templateUrl: './public-landing.html',
  styleUrl: './public-landing.scss'
})
export class PublicLandingComponent implements OnInit, AfterViewInit, OnDestroy {
  private readonly navOffset = 72;
  isNavScrolled = false;
  mobileNavOpen = false;

  readonly invokOssUrl = 'https://github.com/Vrivaans/invok-oss';
  sandboxLoading = false;
  sandboxError = '';

  // --- Hero: Build once, ship anywhere ---
  readonly heroInputs = ['Odoo ERP', 'Trello', 'Bluesky'];
  readonly heroOutputs: HeroOutput[] = HERO_OUTPUTS;
  heroTab = 0;
  heroCopied = false;
  private heroAutoRotate = true;
  private heroTimer: ReturnType<typeof setInterval> | null = null;

  // --- Métricas ---
  readonly stats: LandingStat[] = [
    { target: 68, prefix: '53–', suffix: '%', labelKey: 'LANDING.STATS.TOON' },
    { target: 0, prefix: '', suffix: '', labelKey: 'LANDING.STATS.ZERO_LEAK' },
    { target: 3, prefix: '', suffix: '', labelKey: 'LANDING.STATS.FORMATS' },
    { target: 100, prefix: '', suffix: '%', labelKey: 'LANDING.STATS.LOCAL' }
  ];
  statValues: number[] = this.stats.map(s => s.target);

  readonly howSteps = [1, 2, 3, 4, 5];

  // --- Comparador TOON ---
  readonly toonSamples: ToonSample[] = TOON_SAMPLES;
  toonIndex = 0;
  minifiedJson = false;
  comparison!: ToonComparison;

  // --- Calculadora de ROI ---
  readonly callOptions = [1_000, 10_000, 50_000, 250_000];
  readonly priceOptions = [0.15, 1.25, 3, 15];
  callsPerDay = 10_000;
  pricePerMillion = 3;

  // --- Bento ---
  readonly bentoCards: BentoCard[] = [
    { key: 'ERP', icon: '◎', size: 'wide', tags: ['JSON-RPC', 'Dynamic login', 'Null pruning', 'HTTP 200 retry'] },
    { key: 'SECURITY', icon: '⛨', size: 'tall', tags: ['Server-side encryption', 'Anti-SSRF', 'Egress scrubber', 'Prompt-injection guard'] },
    { key: 'BATCH', icon: '⧉', size: 'normal', tags: ['Multi-provider', 'Native agent memory'] },
    { key: 'PERF', icon: '⚡', size: 'normal', tags: ['High concurrency', 'Instant startup', 'HTTP & stdio'] },
    { key: 'AUTH', icon: '⟳', size: 'normal', tags: ['API Key', 'Bearer', 'Basic Auth', 'Dynamic login'] },
    { key: 'TENANT', icon: '▦', size: 'normal', tags: ['Multi-tenant', 'Token scopes', 'OpenAPI 3.0'] }
  ];

  // --- Casos de uso ---
  readonly combos: UseCaseCombo[] = USE_CASE_COMBOS;
  readonly proofVideos: ProofVideo[] = [
    { id: '7seKdWbP6U0', titleKey: 'LANDING.USE_CASES.VIDEOS.ODOO' },
    { id: 'IsMO1sE7vAc', titleKey: 'LANDING.USE_CASES.VIDEOS.MRP' },
    { id: 'pvSSlQ3orAQ', titleKey: 'LANDING.USE_CASES.VIDEOS.SOCIAL' },
    { id: 'TaQCede3fg0', titleKey: 'LANDING.USE_CASES.VIDEOS.METEO' }
  ];

  private readonly isBrowser: boolean;
  private reducedMotion = false;
  private observers: IntersectionObserver[] = [];
  private copyTimer: ReturnType<typeof setTimeout> | null = null;

  constructor(
    public languageService: LanguageService,
    private authService: AuthService,
    private router: Router,
    private translate: TranslateService,
    private host: ElementRef<HTMLElement>,
    @Inject(PLATFORM_ID) platformId: object
  ) {
    this.isBrowser = isPlatformBrowser(platformId);
    if (this.isBrowser) {
      this.reducedMotion = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
    }
    this.computeComparison();
  }

  get currentLang(): string {
    return this.languageService.getCurrentLang();
  }

  get nextLangLabel(): string {
    return this.currentLang === 'es' ? 'EN' : 'ES';
  }

  get currentHeroOutput(): HeroOutput {
    return this.heroOutputs[this.heroTab];
  }

  get currentSample(): ToonSample {
    return this.toonSamples[this.toonIndex];
  }

  /** Reducción proporcional del tiempo de prefill (depende de tokens de entrada). */
  get prefillSavingPct(): number {
    return this.comparison.savingPct;
  }

  get tokensSavedPerCall(): number {
    return this.comparison.jsonTokens - this.comparison.toonTokens;
  }

  get monthlyTokensSaved(): number {
    return this.tokensSavedPerCall * this.callsPerDay * 30;
  }

  get monthlyUsdSaved(): number {
    return (this.monthlyTokensSaved / 1_000_000) * this.pricePerMillion;
  }

  ngOnInit(): void {
    if (!this.isBrowser || this.reducedMotion) return;
    this.heroTimer = setInterval(() => {
      if (this.heroAutoRotate) this.heroTab = (this.heroTab + 1) % this.heroOutputs.length;
    }, 5200);
  }

  ngAfterViewInit(): void {
    if (!this.isBrowser || this.reducedMotion) return;
    this.setupScrollReveal();
    this.setupStatCounters();
  }

  ngOnDestroy(): void {
    if (this.heroTimer) clearInterval(this.heroTimer);
    if (this.copyTimer) clearTimeout(this.copyTimer);
    this.observers.forEach(o => o.disconnect());
  }

  toggleLanguage(): void {
    this.languageService.toggleLanguage();
  }

  startSandbox(): void {
    if (this.sandboxLoading) {
      return;
    }
    this.sandboxLoading = true;
    this.sandboxError = '';
    this.authService.startQuickTest().subscribe({
      next: () => {
        this.sandboxLoading = false;
        void this.router.navigate(['/home']);
      },
      error: (err) => {
        this.sandboxLoading = false;
        this.sandboxError = err.error?.message || this.translate.instant('AUTH.QUICK_TEST_ERROR');
      }
    });
  }

  selectHeroTab(index: number): void {
    this.heroAutoRotate = false;
    this.heroTab = index;
  }

  pauseHero(paused: boolean): void {
    // Pausa la rotación mientras el usuario lee el panel (sin anular una selección manual)
    if (paused) this.heroAutoRotate = false;
  }

  copyHeroCode(): void {
    if (!this.isBrowser || !navigator.clipboard) return;
    navigator.clipboard.writeText(this.currentHeroOutput.code).then(() => {
      this.heroCopied = true;
      if (this.copyTimer) clearTimeout(this.copyTimer);
      this.copyTimer = setTimeout(() => (this.heroCopied = false), 1600);
    });
  }

  selectSample(index: number): void {
    this.toonIndex = index;
    this.computeComparison();
  }

  setMinified(minified: boolean): void {
    this.minifiedJson = minified;
    this.computeComparison();
  }

  scrollToSection(sectionId: string): void {
    this.mobileNavOpen = false;
    const target = document.getElementById(sectionId);
    if (!target) return;
    const top = window.scrollY + target.getBoundingClientRect().top - this.navOffset;
    window.scrollTo({ top, behavior: this.reducedMotion ? 'auto' : 'smooth' });
  }

  scrollToTop(): void {
    window.scrollTo({ top: 0, behavior: this.reducedMotion ? 'auto' : 'smooth' });
  }

  thumbnailUrl(videoId: string): string {
    return `https://img.youtube.com/vi/${videoId}/hqdefault.jpg`;
  }

  youtubeUrl(videoId: string): string {
    return `https://youtu.be/${videoId}`;
  }

  formatCompact(value: number): string {
    return new Intl.NumberFormat(this.currentLang === 'es' ? 'es-AR' : 'en-US', {
      notation: 'compact',
      maximumFractionDigits: 1
    }).format(value);
  }

  formatUsd(value: number): string {
    return new Intl.NumberFormat(this.currentLang === 'es' ? 'es-AR' : 'en-US', {
      style: 'currency',
      currency: 'USD',
      maximumFractionDigits: value < 100 ? 2 : 0
    }).format(value);
  }

  @HostListener('window:scroll')
  onWindowScroll(): void {
    this.isNavScrolled = window.scrollY > 24;
  }

  // --- Internos ---

  private computeComparison(): void {
    const payload = this.currentSample.payload as Parameters<typeof sanitizeToolResponse>[0];
    const json = this.minifiedJson ? JSON.stringify(payload) : JSON.stringify(payload, null, 2);
    const toon = sanitizeToolResponse(payload);
    const jsonTokens = estimateTokens(json);
    const toonTokens = estimateTokens(toon);
    this.comparison = {
      json,
      toon,
      jsonChars: json.length,
      toonChars: toon.length,
      jsonTokens,
      toonTokens,
      savingPct: Math.round((1 - toonTokens / jsonTokens) * 100)
    };
  }

  private setupScrollReveal(): void {
    const elements = this.host.nativeElement.querySelectorAll<HTMLElement>('.reveal');
    if (!elements.length) return;

    const observer = new IntersectionObserver(
      entries => {
        entries.forEach(entry => {
          if (entry.isIntersecting) {
            entry.target.classList.add('revealed');
            observer.unobserve(entry.target);
          }
        });
      },
      { threshold: 0.12 }
    );

    elements.forEach(el => observer.observe(el));
    this.observers.push(observer);
  }

  private setupStatCounters(): void {
    const band = this.host.nativeElement.querySelector('.stats-band');
    if (!band) return;

    this.statValues = this.stats.map(() => 0);
    const observer = new IntersectionObserver(
      entries => {
        if (!entries.some(e => e.isIntersecting)) return;
        observer.disconnect();
        this.animateStats();
      },
      { threshold: 0.3 }
    );

    observer.observe(band);
    this.observers.push(observer);
  }

  private animateStats(): void {
    const duration = 1300;
    const start = performance.now();
    const tick = (now: number) => {
      const progress = Math.min((now - start) / duration, 1);
      const eased = 1 - Math.pow(1 - progress, 3);
      this.statValues = this.stats.map(s => Math.round(s.target * eased));
      if (progress < 1) requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  }
}
