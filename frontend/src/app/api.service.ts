import { Injectable, inject } from '@angular/core';
import { HttpClient } from '@angular/common/http';
import { Observable } from 'rxjs';

export interface ApiTool {
    id?: number;
    name: string;
    code: string;
    description: string;
    providerId?: number;
    providerName?: string;
    baseUrl?: string;
    endpointPath: string;
    httpMethod: string;
    bodyPayloadTemplate?: string;
    authenticationType?: string;
    apiKeyLocation?: string;
    apiKeyName?: string;
    apiKeyValue?: string;
    enabled: boolean;
    healthy?: boolean;
    isExportable?: boolean;
    parameters?: any[];
}

export interface AnalyticsSummary {
    totalExecutions: number;
    successfulExecutions: number;
    successRatePercentage: number;
    averageLatencyMs: number;
    totalRawChars?: number;
    totalToonChars?: number;
    savedChars?: number;
    toonSavingsPercentage?: number;
}

export interface ToolExecutionLog {
    id: number;
    toolName: string;
    sessionId: string;
    requestPayload: string;
    responsePayload: string;
    toonResponsePayload?: string | null;
    rawResponseSize?: number | null;
    toonResponseSize?: number | null;
    executionTimeMs: number;
    success: boolean;
    errorMessage: string;
    executedAt: string;
}

export interface ToolTestResponse {
    success: boolean;
    toolId: number;
    toolCode: string;
    toolName: string;
    rawResult?: unknown;
    compactJson?: string | null;
    prettyJson?: string | null;
    toonOutput?: string | null;
    executionTimeMs: number;
    rawChars: number;
    toonChars: number;
    savedChars: number;
    savingsPercentage: number;
    errorMessage?: string | null;
}

export interface PageResponse<T> {
    content: T[];
    totalElements: number;
    totalPages: number;
    size: number;
    number: number;
}

export interface McpTool {
    name: string;
    description: string;
    inputSchema: any;
}

export interface McpListResponse {
    result: {
        tools: McpTool[];
    };
}

export interface InvokGuideResponse {
    [key: string]: any;
}

export interface OAuthPresetSummary {
    id: string;
    displayName: string;
    grantType: string;
    categories: string[];
    hasConnectionConfig: boolean;
    suggestedBaseUrl: string | null;
}

export interface OAuthPresetConnectionField {
    type: string;
    title: string;
    description?: string;
    required?: boolean;
    example?: string;
    pattern?: string;
    automated?: boolean;
}

export interface OAuthPresetDetail {
    id: string;
    displayName: string;
    source: string;
    categories: string[];
    authMode: string;
    grantType: string;
    authorizationUrl: string | null;
    tokenUrl: string | null;
    defaultScopes: string | null;
    suggestedBaseUrl: string | null;
    connectionConfig: Record<string, OAuthPresetConnectionField>;
    pkce: boolean;
}

export interface ApplyOAuthPresetRequest {
    connectionConfig?: Record<string, string>;
    providerCode?: string;
    providerName?: string;
    baseUrl?: string;
}

export interface ApplyOAuthPresetResponse {
    oauthPresetId: string;
    displayName: string;
    suggestedProviderName: string;
    grantType: string;
    pkce: boolean;
    authenticationType: string;
    isOauth2: boolean;
    baseUrl: string | null;
    oauth2AuthorizationUrl: string;
    oauth2TokenUrl: string;
    oauth2Scopes: string;
    oauth2RedirectUri: string;
    connectionConfigSchema: Record<string, OAuthPresetConnectionField>;
}

@Injectable({
    providedIn: 'root'
})
export class ApiService {
    private http = inject(HttpClient);

    getConnectivityStatus(): Observable<{count: number}> {
        return this.http.get<{count: number}>('/admin/setup/status');
    }

    // Tools guardadas en BD (Admin API)
    getStoredTools(): Observable<ApiTool[]> {
        return this.http.get<ApiTool[]>('/admin/tools/api');
    }

    // Tools activas disponibles para el agente (MCP API)
    getActiveTools(): Observable<McpListResponse> {
        return this.http.get<McpListResponse>('/mcp/tools/list');
    }

    // Registrar nueva herramienta en BD (Admin API)
    createApiTool(tool: ApiTool): Observable<ApiTool> {
        return this.http.post<ApiTool>('/admin/tools/api', tool);
    }

    // Actualizar herramienta existente en BD (Admin API)
    updateApiTool(id: number, tool: ApiTool): Observable<ApiTool> {
        return this.http.put<ApiTool>(`/admin/tools/api/${id}`, tool);
    }

    // Toggle estado activo/inactivo de una herramienta individual
    toggleApiTool(id: number, enabled: boolean): Observable<ApiTool> {
        return this.http.patch<ApiTool>(`/admin/tools/api/${id}/status?enabled=${enabled}`, {});
    }

    // Toggle estado activo/inactivo de todas las herramientas de un proveedor
    toggleProviderTools(providerId: number, enabled: boolean): Observable<{ providerId: number, providerName: string, affectedTools: number, enabled: boolean }> {
        return this.http.patch<{ providerId: number, providerName: string, affectedTools: number, enabled: boolean }>(`/admin/providers/${providerId}/tools/status?enabled=${enabled}`, {});
    }

    createApiToolsBatch(tools: ApiTool[]): Observable<any> {
        return this.http.post<any>('/admin/tools/api/batch', tools);
    }

    createApiProvider(provider: any): Observable<any> {
        return this.http.post<any>('/admin/providers', provider);
    }

    updateApiProvider(id: number, provider: any): Observable<any> {
        return this.http.put<any>(`/admin/providers/${id}`, provider);
    }

    getApiProviders(): Observable<any[]> {
        return this.http.get<any[]>('/admin/providers');
    }

    getExportableProviders(ids?: number[]): Observable<any[]> {
        let url = '/api/export/providers';
        if (ids && ids.length > 0) {
            url += `?ids=${ids.join(',')}`;
        }
        return this.http.get<any[]>(url);
    }

    getN8nWorkflowExport(ids?: number[], name?: string): Observable<Blob> {
        let url = '/api/export/n8n-workflow';
        const params: string[] = [];
        if (ids && ids.length > 0) {
            params.push(`ids=${ids.join(',')}`);
        }
        if (name) {
            params.push(`name=${encodeURIComponent(name)}`);
        }
        if (params.length > 0) {
            url += `?${params.join('&')}`;
        }
        return this.http.get(url, { responseType: 'blob' });
    }

    // Exporta los providers seleccionados como un servidor MCP standalone en Go (ZIP)
    getMcpBridgeExport(ids?: number[], name?: string): Observable<Blob> {
        let url = '/api/export/mcp-bridge';
        const params: string[] = [];
        if (ids && ids.length > 0) {
            params.push(`ids=${ids.join(',')}`);
        }
        if (name) {
            params.push(`name=${encodeURIComponent(name)}`);
        }
        if (params.length > 0) {
            url += `?${params.join('&')}`;
        }
        return this.http.get(url, { responseType: 'blob' });
    }

    importProviders(payload: string): Observable<any> {
        return this.http.post<any>('/api/import/providers', payload, {
            headers: { 'Content-Type': 'text/plain' }
        });
    }

    // Eliminar herramienta en BD (Admin API)
    deleteApiTool(id: number): Observable<void> {
        return this.http.delete<void>(`/admin/tools/api/${id}`);
    }

    // Eliminar proveedor en BD (Admin API)
    deleteApiProvider(id: number): Observable<void> {
        return this.http.delete<void>(`/admin/providers/${id}`);
    }

    completeOnboarding(): Observable<any> {
        return this.http.post<any>('/admin/onboarding/complete', {});
    }

    // Analytics endpoints
    getAnalyticsSummary(days: number = 30): Observable<AnalyticsSummary> {
        return this.http.get<AnalyticsSummary>(`/admin/analytics/summary?days=${days}`);
    }

    getExecutionLogs(page: number = 0, size: number = 20): Observable<PageResponse<ToolExecutionLog>> {
        return this.http.get<PageResponse<ToolExecutionLog>>(`/admin/analytics/logs?page=${page}&size=${size}`);
    }

    getInvokGuide(lang: string = 'es'): Observable<InvokGuideResponse> {
        return this.http.get<InvokGuideResponse>(`/public/invok/guide/v1?lang=${encodeURIComponent(lang)}`);
    }

    refreshToolCache(): Observable<any> {
        return this.http.post<any>('/admin/tools/api/cache/refresh', {});
    }

    testApiTool(id: number, parameters: Record<string, unknown>): Observable<ToolTestResponse> {
        return this.http.post<ToolTestResponse>(`/admin/tools/api/${id}/test`, parameters ?? {});
    }

    getOAuthPresets(): Observable<OAuthPresetSummary[]> {
        return this.http.get<OAuthPresetSummary[]>('/admin/oauth2/presets');
    }

    getOAuthPreset(id: string): Observable<OAuthPresetDetail> {
        return this.http.get<OAuthPresetDetail>(`/admin/oauth2/presets/${encodeURIComponent(id)}`);
    }

    applyOAuthPreset(id: string, request: ApplyOAuthPresetRequest): Observable<ApplyOAuthPresetResponse> {
        return this.http.post<ApplyOAuthPresetResponse>(
            `/admin/oauth2/presets/${encodeURIComponent(id)}/apply`,
            request
        );
    }
}
