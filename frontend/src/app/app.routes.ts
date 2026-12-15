import { Routes } from '@angular/router';
import { HomeComponent } from './home/home';
import { ToolsComponent } from './tools/tools';
import { AnalyticsComponent } from './analytics/analytics';
import { SetupComponent } from './auth/setup/setup';
import { VerifyEmailComponent } from './auth/verify-email/verify-email';
import { LoginComponent } from './auth/login/login';
import { TokenManagementComponent } from './token-management/token-management';
import { authGuard } from './auth-guard';
import { McpGuideComponent } from './guide/mcp/mcp';
import { IntegrationsGuideComponent } from './guide/integrations/integrations';
import { TutorialsGuideComponent } from './guide/tutorials/tutorials';
import { PublicLandingComponent } from './public-landing/public-landing';

export const routes: Routes = [
    { path: '', component: PublicLandingComponent },
    { path: 'presentation', redirectTo: '', pathMatch: 'full' },
    { path: 'landing', redirectTo: '', pathMatch: 'full' },
    { path: 'auth/register', component: SetupComponent, canActivate: [authGuard] },
    { path: 'auth/verify-email', component: VerifyEmailComponent, canActivate: [authGuard] },
    { path: 'guide/mcp', component: McpGuideComponent, canActivate: [authGuard] },
    { path: 'guide/integrations', component: IntegrationsGuideComponent, canActivate: [authGuard] },
    { path: 'tutoriales', component: TutorialsGuideComponent, canActivate: [authGuard] },
    { path: 'tutorials', component: TutorialsGuideComponent, canActivate: [authGuard] },
    { path: 'auth/login', component: LoginComponent, canActivate: [authGuard] },
    { path: 'home', component: HomeComponent, canActivate: [authGuard] },
    { path: 'tools', component: ToolsComponent, canActivate: [authGuard] },
    { path: 'analytics', component: AnalyticsComponent, canActivate: [authGuard] },
    { path: 'token', component: TokenManagementComponent, canActivate: [authGuard] },
    { path: '**', redirectTo: '/home' }
];
