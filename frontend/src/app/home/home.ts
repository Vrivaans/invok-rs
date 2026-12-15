import { Component, ElementRef, OnInit, ViewChild, inject } from '@angular/core';
import { CommonModule } from '@angular/common';
import { FormBuilder, FormGroup, ReactiveFormsModule, Validators, FormArray, FormsModule } from '@angular/forms';
import { RouterLink } from '@angular/router';
import { ApiService, ApiTool, ToolTestResponse } from '../api.service';
import { AuthService, AuthStatus } from '../auth.service';
import { TranslateModule, TranslateService } from '@ngx-translate/core';


@Component({
    selector: 'app-home',
    standalone: true,
    imports: [CommonModule, ReactiveFormsModule, FormsModule, RouterLink, TranslateModule],
    templateUrl: './home.html',
    styleUrl: './home.scss'
})
export class HomeComponent implements OnInit {
    private apiService = inject(ApiService);
    private authService = inject(AuthService);
    private fb = inject(FormBuilder);
    private translate = inject(TranslateService);

    @ViewChild('sandboxExportDialog') sandboxExportDialogRef?: ElementRef<HTMLDialogElement>;
    @ViewChild('testToolDialog') testToolDialogRef?: ElementRef<HTMLDialogElement>;
    private dialogPressedOutside = new WeakMap<HTMLDialogElement, boolean>();

    authStatus: AuthStatus | null = null;
    sandboxBridgeToken: string | null = null;
    sandboxTokenCopied = false;
    sandboxSnippetCopied = false;

    storedTools: ApiTool[] = [];
    groupedStoredTools: { providerName: string, providerId?: number, tools: ApiTool[] }[] = [];
    // Active tools are tools with enabled=true — derived client-side, no extra request needed
    get activeTools(): ApiTool[] {
        return this.storedTools.filter(t => t.enabled);
    }

    error: string | null = null;

    // Inline Tool Tester (JSON vs TOON) State
    toolToTest: ApiTool | null = null;
    testParams: Record<string, string> = {};
    isRunningTest = false;
    testResult: ToolTestResponse | null = null;
    testError = '';

    // Toggle state tracking
    togglingToolIds = new Set<number>();
    togglingGroupIds = new Set<number>();

    // Delete Modal State
    showDeleteModal = false;
    toolToDelete: number | null = null;
    toolToDeleteName: string = '';

    // Delete Provider Modal State
    showDeleteProviderModal = false;
    providerToDelete: number | null = null;
    providerToDeleteName: string = '';

    // Edit Modal State
    showEditModal = false;
    toolToEdit: ApiTool | null = null;
    editForm: FormGroup;
    isSubmittingEdit = false;

    // Export Modal State
    showExportModal = false;
    exportableProviders: any[] = [];
    selectedToolCodes = new Set<string>();
    exportSearchQuery = '';
    isExporting = false;
    invokUrl = window.location.origin;
    mcpServerName = '';

    // Cache Refresh State
    isSubmittingRefresh = false;
    refreshSuccessMessage = '';
    refreshErrorMessage = '';

    // Welcome Onboarding
    showWelcomeModal = false;

    constructor() {
        this.editForm = this.fb.group({
            name: ['', Validators.required],
            code: [''],
            description: ['', Validators.required],
            endpointPath: ['', Validators.required],
            httpMethod: ['GET', Validators.required],
            bodyPayloadTemplate: [''],
            enabled: [true],
            isExportable: [false],
            parameters: this.fb.array([])
        });
    }

    get parameters() {
        return this.editForm.get('parameters') as FormArray;
    }

    addParameter() {
        const parameterForm = this.fb.group({
            name: ['', Validators.required],
            type: ['STRING', Validators.required],
            description: ['', Validators.required],
            required: [true],
            defaultValue: ['']
        });
        this.parameters.push(parameterForm);
    }

    removeParameter(index: number) {
        this.parameters.removeAt(index);
    }

    ngOnInit() {
        this.sandboxBridgeToken = this.authService.getSandboxBridgeToken();
        this.loadAuthStatus();
        this.loadData();
        this.checkFirstLogin();
    }

    loadAuthStatus(fresh = false) {
        this.authService.getAuthStatus(fresh).subscribe({
            next: (status) => {
                this.authStatus = status;
                if (!status.testAccount) {
                    this.sandboxBridgeToken = null;
                }
            },
            error: () => { /* keep existing status */ }
        });
    }

    get isTestAccount(): boolean {
        return !!this.authStatus?.testAccount || this.authStatus?.planType === 'TEST';
    }

    get isFreePlan(): boolean {
        return !this.isTestAccount && this.authStatus?.planType === 'FREE';
    }

    get sandboxRemainingLabel(): string {
        const exp = this.authStatus?.sandboxExpiresAt;
        if (!exp) {
            return '48h';
        }
        const diffMs = Math.max(0, new Date(exp).getTime() - Date.now());
        const totalMinutes = Math.floor(diffMs / 60_000);
        const hours = Math.floor(totalMinutes / 60);
        const minutes = totalMinutes % 60;
        return `${hours}h ${minutes}m`;
    }

    get sandboxMcpSnippet(): string {
        const token = this.sandboxBridgeToken || '<YOUR_INVOK_TOKEN>';
        return JSON.stringify({
            mcpServers: {
                'invok-sandbox': {
                    type: 'streamable-http',
                    url: `${this.invokUrl}/mcp`,
                    headers: {
                        'X-Invok-Token': token
                    }
                }
            }
        }, null, 2);
    }

    copySandboxValue(kind: 'token' | 'snippet'): void {
        const text = kind === 'token' ? (this.sandboxBridgeToken || '') : this.sandboxMcpSnippet;
        if (!text || typeof navigator === 'undefined' || !navigator.clipboard?.writeText) {
            return;
        }
        navigator.clipboard.writeText(text).then(() => {
            if (kind === 'token') {
                this.sandboxTokenCopied = true;
                setTimeout(() => (this.sandboxTokenCopied = false), 2000);
            } else {
                this.sandboxSnippetCopied = true;
                setTimeout(() => (this.sandboxSnippetCopied = false), 2000);
            }
        });
    }

    checkFirstLogin() {
        const isFirstLogin = localStorage.getItem('firstLogin') === 'true';
        if (isFirstLogin) {
            this.showWelcomeModal = true;
        }
    }

    closeWelcomeModal() {
        this.showWelcomeModal = false;
        localStorage.removeItem('firstLogin');
        this.apiService.completeOnboarding().subscribe({
            next: () => console.log('Onboarding completed'),
            error: (err) => console.error('Error completing onboarding', err)
        });
    }

    loadData() {
        this.apiService.getStoredTools().subscribe({
            next: (tools) => {
                this.storedTools = tools;
                this.updateGroupedTools();
            },
            error: (err) => console.error('Error fetching stored tools', err)
        });
    }

    private updateGroupedTools() {
        const map = new Map<string, { providerName: string, providerId?: number, tools: ApiTool[] }>();
        this.storedTools.forEach(tool => {
            const pName = tool.providerName || 'Proveedores Nativos/Sin Especificar';
            if (!map.has(pName)) {
                map.set(pName, { providerName: pName, providerId: tool.providerId, tools: [] });
            }
            map.get(pName)!.tools.push(tool);
        });
        this.groupedStoredTools = Array.from(map.values());
    }


    deleteTool(id: number, name: string, event: Event) {
        event.preventDefault();
        event.stopPropagation();
        this.toolToDelete = id;
        this.toolToDeleteName = name;
        this.showDeleteModal = true;
    }

    isTogglingTool(id?: number): boolean {
        return id !== undefined && this.togglingToolIds.has(id);
    }

    isTogglingGroup(providerId?: number): boolean {
        return providerId !== undefined && this.togglingGroupIds.has(providerId);
    }

    isGroupActive(group: { providerName: string, providerId?: number, tools: ApiTool[] }): boolean {
        return group.tools.length > 0 && group.tools.some(t => t.enabled);
    }

    getActiveToolsCount(group: { providerName: string, providerId?: number, tools: ApiTool[] }): number {
        return group.tools.filter(t => t.enabled).length;
    }

    toggleTool(tool: ApiTool, event: Event) {
        event.preventDefault();
        event.stopPropagation();
        if (!tool.id || this.togglingToolIds.has(tool.id)) return;

        const previousEnabled = tool.enabled;
        const previousHealthy = tool.healthy;
        const targetEnabled = !previousEnabled;

        tool.enabled = targetEnabled;
        tool.healthy = targetEnabled;
        this.togglingToolIds.add(tool.id);

        this.apiService.toggleApiTool(tool.id, targetEnabled).subscribe({
            next: (updated) => {
                tool.enabled = updated.enabled;
                tool.healthy = updated.healthy;
                this.togglingToolIds.delete(tool.id!);
            },
            error: (err) => {
                tool.enabled = previousEnabled;
                tool.healthy = previousHealthy;
                this.togglingToolIds.delete(tool.id!);
                console.error('Error toggling tool status', err);
            }
        });
    }

    toggleGroup(group: { providerName: string, providerId?: number, tools: ApiTool[] }, event: Event) {
        event.preventDefault();
        event.stopPropagation();
        if (!group.providerId || this.togglingGroupIds.has(group.providerId)) return;

        const currentActive = this.isGroupActive(group);
        const targetEnabled = !currentActive;

        const snapshots = group.tools.map(t => ({ tool: t, enabled: t.enabled, healthy: t.healthy }));

        group.tools.forEach(t => {
            t.enabled = targetEnabled;
            t.healthy = targetEnabled;
        });
        this.togglingGroupIds.add(group.providerId);

        this.apiService.toggleProviderTools(group.providerId, targetEnabled).subscribe({
            next: (res) => {
                group.tools.forEach(t => {
                    t.enabled = res.enabled;
                    t.healthy = res.enabled;
                });
                this.togglingGroupIds.delete(group.providerId!);
            },
            error: (err) => {
                snapshots.forEach(s => {
                    s.tool.enabled = s.enabled;
                    s.tool.healthy = s.healthy;
                });
                this.togglingGroupIds.delete(group.providerId!);
                console.error('Error toggling group status', err);
            }
        });
    }

    closeDeleteModal() {
        this.showDeleteModal = false;
        this.toolToDelete = null;
        this.toolToDeleteName = '';
    }

    confirmDelete() {
        if (this.toolToDelete !== null) {
            this.apiService.deleteApiTool(this.toolToDelete).subscribe({
                next: () => {
                    this.loadData();
                    this.closeDeleteModal();
                },
                error: (err) => console.error('Error deleting tool', err)
            });
        }
    }

    deleteProvider(id: number | undefined, name: string, event: Event) {
        event.preventDefault();
        event.stopPropagation();
        if (id === undefined) return;
        this.providerToDelete = id;
        this.providerToDeleteName = name;
        this.showDeleteProviderModal = true;
    }

    closeDeleteProviderModal() {
        this.showDeleteProviderModal = false;
        this.providerToDelete = null;
        this.providerToDeleteName = '';
    }

    confirmDeleteProvider() {
        if (this.providerToDelete !== null) {
            this.apiService.deleteApiProvider(this.providerToDelete).subscribe({
                next: () => {
                    this.loadData();
                    this.closeDeleteProviderModal();
                },
                error: (err) => console.error('Error deleting provider', err)
            });
        }
    }

    // Edit Logic
    openEditModal(tool: ApiTool) {
        this.toolToEdit = tool;

        this.parameters.clear();
        if (tool.parameters && tool.parameters.length > 0) {
            tool.parameters.forEach(p => {
                this.parameters.push(this.fb.group({
                    id: [p.id],
                    name: [p.name, Validators.required],
                    type: [p.type || 'STRING', Validators.required],
                    description: [p.description || '', Validators.required],
                    required: [p.required !== undefined ? p.required : true],
                    defaultValue: [p.defaultValue || '']
                }));
            });
        }

        this.editForm.patchValue({
            name: tool.name,
            code: tool.code,
            description: tool.description,
            endpointPath: tool.endpointPath,
            httpMethod: tool.httpMethod,
            bodyPayloadTemplate: tool.bodyPayloadTemplate || '',
            enabled: tool.enabled,
            isExportable: tool.isExportable || false
        });
        this.showEditModal = true;
    }

    closeEditModal() {
        this.showEditModal = false;
        this.toolToEdit = null;
        this.editForm.reset();
        this.error = null;
    }

    saveEditChanges() {
        if (this.editForm.invalid || !this.toolToEdit || !this.toolToEdit.id) {
            this.editForm.markAllAsTouched();
            return;
        }

        this.isSubmittingEdit = true;
        this.error = null;

        const updatedData = {
            ...this.toolToEdit, // Preserve provider configs, api keys etc
            ...this.editForm.value
        };

        this.apiService.updateApiTool(this.toolToEdit.id, updatedData).subscribe({
            next: () => {
                this.isSubmittingEdit = false;
                this.loadData();
                this.closeEditModal();
            },
            error: (err) => {
                this.isSubmittingEdit = false;
                if (err.error && err.error.message) {
                    this.error = err.error.message;
                } else {
                    this.error = this.translate.instant('ERRORS.UPDATE_TOOL');
                }
                console.error('Error updating tool', err);
            }
        });
    }

    // Export Logic
    openExportModal() {
        if (this.isTestAccount || this.authStatus?.exportsDisabled) {
            this.openSandboxExportDialog();
            return;
        }
        this.selectedToolCodes.clear();
        this.exportSearchQuery = '';
        this.apiService.getExportableProviders().subscribe({
            next: (data) => {
                this.exportableProviders = data;
                this.showExportModal = true;
            },
            error: (err) => {
                console.error('Error fetching exportable providers', err);
                if (err.status === 403) {
                    this.openSandboxExportDialog();
                } else {
                    alert('No se pudieron cargar los proveedores exportables.');
                }
            }
        });
    }

    openSandboxExportDialog(): void {
        const dialog = this.sandboxExportDialogRef?.nativeElement;
        if (!dialog || dialog.open) {
            return;
        }
        dialog.returnValue = '';
        dialog.showModal();
    }

    closeSandboxExportDialog(): void {
        const dialog = this.sandboxExportDialogRef?.nativeElement;
        if (dialog?.open) {
            dialog.close();
        }
    }

    openTestModal(tool: ApiTool, event: Event): void {
        event.preventDefault();
        event.stopPropagation();
        this.toolToTest = tool;
        this.testResult = null;
        this.testError = '';
        this.isRunningTest = false;
        this.testParams = {};
        if (tool.parameters) {
            tool.parameters.forEach((p: any) => {
                this.testParams[p.name] = p.defaultValue ?? '';
            });
        }
        const dialog = this.testToolDialogRef?.nativeElement;
        if (dialog && !dialog.open) {
            dialog.returnValue = '';
            dialog.showModal();
        }
    }

    closeTestModal(): void {
        const dialog = this.testToolDialogRef?.nativeElement;
        if (dialog?.open) {
            dialog.close();
        }
    }

    onDialogClose(dialog: HTMLDialogElement, kind: 'export' | 'test'): void {
        dialog.returnValue = '';
        if (kind === 'test') {
            this.toolToTest = null;
            this.testResult = null;
            this.testError = '';
            this.isRunningTest = false;
        }
    }

    onDialogPointerDown(event: PointerEvent, dialog: HTMLDialogElement): void {
        if ('closedBy' in HTMLDialogElement.prototype) {
            return;
        }
        this.dialogPressedOutside.set(dialog, this.isPointerOutsideDialog(event, dialog));
    }

    onDialogPointerUp(event: PointerEvent, dialog: HTMLDialogElement): void {
        if ('closedBy' in HTMLDialogElement.prototype) {
            return;
        }
        const pressedOutside = this.dialogPressedOutside.get(dialog) ?? false;
        this.dialogPressedOutside.set(dialog, false);
        if (pressedOutside && this.isPointerOutsideDialog(event, dialog)) {
            dialog.close();
        }
    }

    private isPointerOutsideDialog(event: PointerEvent, dialog: HTMLDialogElement): boolean {
        const r = dialog.getBoundingClientRect();
        return event.clientX < r.left || event.clientX > r.right
            || event.clientY < r.top || event.clientY > r.bottom;
    }

    runToolTest(): void {
        if (!this.toolToTest?.id || this.isRunningTest) {
            return;
        }
        this.isRunningTest = true;
        this.testError = '';
        this.testResult = null;

        const payload: Record<string, unknown> = {};
        const paramsMeta = this.toolToTest.parameters || [];
        Object.entries(this.testParams).forEach(([key, rawVal]) => {
            if (rawVal === undefined || rawVal === null || rawVal === '') {
                return;
            }
            const meta = paramsMeta.find((p: any) => p.name === key);
            if (meta?.type === 'NUMBER') {
                const num = Number(rawVal);
                payload[key] = Number.isNaN(num) ? rawVal : num;
            } else if (meta?.type === 'BOOLEAN') {
                payload[key] = String(rawVal).toLowerCase() === 'true';
            } else {
                payload[key] = rawVal;
            }
        });

        this.apiService.testApiTool(this.toolToTest.id, payload).subscribe({
            next: (res) => {
                this.isRunningTest = false;
                this.testResult = res;
                if (!res.success && res.errorMessage) {
                    this.testError = res.errorMessage;
                }
                this.loadAuthStatus(true);
            },
            error: (err) => {
                this.isRunningTest = false;
                this.testError = err.error?.message || err.error?.error || this.translate.instant('HOME.TEST_MODAL.ERROR_GENERIC');
                this.loadAuthStatus(true);
            }
        });
    }

    closeExportModal() {
        this.showExportModal = false;
        this.exportableProviders = [];
        this.selectedToolCodes.clear();
        this.exportSearchQuery = '';
    }

    get filteredExportableProviders(): any[] {
        if (!this.exportSearchQuery || !this.exportSearchQuery.trim()) {
            return this.exportableProviders;
        }
        const query = this.exportSearchQuery.toLowerCase().trim();
        
        return this.exportableProviders.map(provider => {
            const providerMatches = provider.name.toLowerCase().includes(query) || 
                                    (provider.baseUrl && provider.baseUrl.toLowerCase().includes(query));
                                    
            const matchedTools = provider.tools ? provider.tools.filter((tool: any) => 
                tool.name.toLowerCase().includes(query) || 
                tool.code.toLowerCase().includes(query) ||
                (tool.description && tool.description.toLowerCase().includes(query))
            ) : [];
            
            const toolsToShow = providerMatches ? (provider.tools || []) : matchedTools;
            
            if (providerMatches || matchedTools.length > 0) {
                return {
                    ...provider,
                    tools: toolsToShow
                };
            }
            return null;
        }).filter(p => p !== null);
    }

    toggleToolSelection(tool: any) {
        if (this.selectedToolCodes.has(tool.code)) {
            this.selectedToolCodes.delete(tool.code);
        } else {
            this.selectedToolCodes.add(tool.code);
        }
    }

    isProviderFullySelected(provider: any): boolean {
        if (!provider.tools || provider.tools.length === 0) return false;
        return provider.tools.every((t: any) => this.selectedToolCodes.has(t.code));
    }

    isProviderPartiallySelected(provider: any): boolean {
        if (!provider.tools || provider.tools.length === 0) return false;
        const selectedCount = provider.tools.filter((t: any) => this.selectedToolCodes.has(t.code)).length;
        return selectedCount > 0 && selectedCount < provider.tools.length;
    }

    toggleProviderSelection(provider: any) {
        const isFullySelected = this.isProviderFullySelected(provider);
        if (isFullySelected) {
            if (provider.tools) {
                provider.tools.forEach((t: any) => this.selectedToolCodes.delete(t.code));
            }
        } else {
            if (provider.tools) {
                provider.tools.forEach((t: any) => this.selectedToolCodes.add(t.code));
            }
        }
    }

    selectAllExport() {
        if (this.isAllToolsSelected()) {
            this.selectedToolCodes.clear();
        } else {
            this.exportableProviders.forEach(p => {
                if (p.tools) {
                    p.tools.forEach((t: any) => this.selectedToolCodes.add(t.code));
                }
            });
        }
    }

    isAllToolsSelected(): boolean {
        let totalToolsCount = 0;
        this.exportableProviders.forEach(p => {
            if (p.tools) totalToolsCount += p.tools.length;
        });
        return totalToolsCount > 0 && this.selectedToolCodes.size === totalToolsCount;
    }

    exportSelectedProviders() {
        this.isExporting = true;

        const providersToExport = this.exportableProviders.map(provider => {
            const tools = provider.tools ? provider.tools.filter((t: any) => this.selectedToolCodes.has(t.code)) : [];
            if (tools.length > 0) {
                return {
                    ...provider,
                    tools: tools
                };
            }
            return null;
        }).filter(p => p !== null);

        if (providersToExport.length === 0) {
            alert('Por favor, selecciona al menos una herramienta para exportar.');
            this.isExporting = false;
            return;
        }

        const dataStr = JSON.stringify(providersToExport, null, 2);
        const blob = new Blob([dataStr], { type: 'application/json;charset=utf-8' });
        const url = window.URL.createObjectURL(blob);
        const exportFileDefaultName = 'invok_herramientas_publicas.json';

        const linkElement = document.createElement('a');
        linkElement.setAttribute('href', url);
        linkElement.setAttribute('download', exportFileDefaultName);
        document.body.appendChild(linkElement);
        linkElement.click();
        document.body.removeChild(linkElement);
        window.URL.revokeObjectURL(url);

        this.isExporting = false;
        this.closeExportModal();
    }

    exportAsN8nWorkflowProxy() {
        this.isExporting = true;

        const providersToExport = this.exportableProviders.map(provider => {
            const tools = provider.tools ? provider.tools.filter((t: any) => this.selectedToolCodes.has(t.code)) : [];
            if (tools.length > 0) {
                return {
                    ...provider,
                    tools: tools
                };
            }
            return null;
        }).filter(p => p !== null);

        if (providersToExport.length === 0) {
            alert('Por favor, selecciona al menos una herramienta para exportar.');
            this.isExporting = false;
            return;
        }

        const nodes: any[] = [];
        const connections: any = {};
        
        let x = 250;
        let y = 300;
        let index = 1;

        let baseUrl = this.invokUrl ? this.invokUrl.trim() : 'http://localhost:8080';
        if (baseUrl.endsWith('/')) {
            baseUrl = baseUrl.slice(0, -1);
        }

        providersToExport.forEach(provider => {
            if (provider.tools) {
                provider.tools.forEach((tool: any) => {
                    const nodeName = `Invok: ${tool.code}`;
                    const nodeType = 'n8n-nodes-base.httpRequest';
                    
                    const bodyParams: any = {};
                    if (tool.parameters) {
                        tool.parameters.forEach((param: any) => {
                            bodyParams[param.name] = param.defaultValue !== undefined ? param.defaultValue : '';
                        });
                    }

                    const parameters: any = {
                        method: 'POST',
                        url: `${baseUrl}/api/v1/execute/${tool.code}`,
                        sendHeaders: true,
                        headerParameters: {
                            parameters: [
                                {
                                    name: 'X-Invok-Token',
                                    value: 'YOUR_PAT_TOKEN'
                                }
                            ]
                        },
                        sendBody: true,
                        specifyBody: 'json',
                        jsonBody: JSON.stringify(bodyParams, null, 2),
                        options: {}
                    };

                    nodes.push({
                        parameters: parameters,
                        id: `invok-node-${tool.code}-${index++}`,
                        name: nodeName,
                        type: nodeType,
                        typeVersion: 4.2,
                        position: [x, y]
                    });

                    x += 250;
                    if (x > 1500) {
                        x = 250;
                        y += 200;
                    }
                });
            }
        });

        const n8nWorkflow = {
            name: 'Workflow Invok (Proxy)',
            nodes: nodes,
            connections: connections,
            active: false,
            settings: {
                executionOrder: 'v1'
            },
            meta: {
                templateCredsSetupCompleted: true
            }
        };

        const dataStr = JSON.stringify(n8nWorkflow, null, 2);
        const blob = new Blob([dataStr], { type: 'application/json;charset=utf-8' });
        const url = window.URL.createObjectURL(blob);
        const exportFileDefaultName = 'invok_n8n_proxy_workflow.json';

        const linkElement = document.createElement('a');
        linkElement.setAttribute('href', url);
        linkElement.setAttribute('download', exportFileDefaultName);
        document.body.appendChild(linkElement);
        linkElement.click();
        document.body.removeChild(linkElement);
        window.URL.revokeObjectURL(url);

        this.isExporting = false;
        this.closeExportModal();
    }

    private getSelectedExportProviderIds(): number[] {
        return this.exportableProviders
            .filter(provider => provider.tools && provider.tools.some((t: any) => this.selectedToolCodes.has(t.code)))
            .map(provider => provider.id)
            .filter((id): id is number => id !== null && id !== undefined);
    }

    hasOauth2SelectedForMcp(): boolean {
        return this.exportableProviders.some(provider =>
            provider.authenticationType === 'OAUTH2_AUTHORIZATION_CODE' &&
            provider.tools && provider.tools.some((t: any) => this.selectedToolCodes.has(t.code))
        );
    }

    exportAsMcpBridge() {
        const providerIds = this.getSelectedExportProviderIds();
        if (providerIds.length === 0) {
            alert(this.translate.instant('HOME.EXPORT_MODAL.SELECT_AT_LEAST_ONE'));
            return;
        }
        if (this.hasOauth2SelectedForMcp()) {
            alert(this.translate.instant('HOME.EXPORT_MODAL.MCP_OAUTH_WARNING'));
            return;
        }

        this.isExporting = true;
        const serverName = (this.mcpServerName || '').trim() || 'Invok';

        this.apiService.getMcpBridgeExport(providerIds, serverName).subscribe({
            next: (blob) => {
                const sanitized = serverName.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, '') || 'invok';
                const binaryName = sanitized.endsWith('-mcp') ? sanitized : `${sanitized}-mcp`;
                const url = window.URL.createObjectURL(blob);
                const linkElement = document.createElement('a');
                linkElement.setAttribute('href', url);
                linkElement.setAttribute('download', `${binaryName}-server.zip`);
                document.body.appendChild(linkElement);
                linkElement.click();
                document.body.removeChild(linkElement);
                window.URL.revokeObjectURL(url);
                this.isExporting = false;
                this.closeExportModal();
            },
            error: async (err) => {
                console.error('Error downloading MCP bridge', err);
                let message = this.translate.instant('HOME.EXPORT_MODAL.MCP_ERROR');
                if (err.error instanceof Blob) {
                    try {
                        const parsed = JSON.parse(await err.error.text());
                        if (parsed.message) message = parsed.message;
                    } catch { /* keep generic message */ }
                }
                alert(message);
                this.isExporting = false;
            }
        });
    }

    exportAsN8nWorkflowDirect() {
        this.isExporting = true;

        const providerIds = this.getSelectedExportProviderIds();

        if (providerIds.length === 0) {
            alert('Por favor, selecciona al menos una herramienta para exportar.');
            this.isExporting = false;
            return;
        }

        this.apiService.getN8nWorkflowExport(providerIds, 'Invok — Direct API Export').subscribe({
            next: (blob) => {
                const url = window.URL.createObjectURL(blob);
                const linkElement = document.createElement('a');
                linkElement.setAttribute('href', url);
                linkElement.setAttribute('download', 'invok_n8n_direct_workflow.json');
                document.body.appendChild(linkElement);
                linkElement.click();
                document.body.removeChild(linkElement);
                window.URL.revokeObjectURL(url);
                this.isExporting = false;
                this.closeExportModal();
            },
            error: (err) => {
                console.error('Error downloading direct workflow', err);
                alert('Ocurrió un error al descargar el flujo directo de n8n.');
                this.isExporting = false;
            }
        });
    }

    refreshCache() {
        this.isSubmittingRefresh = true;
        this.refreshSuccessMessage = '';
        this.refreshErrorMessage = '';
        this.apiService.refreshToolCache().subscribe({
            next: (res) => {
                this.isSubmittingRefresh = false;
                const match = (res.message || '').match(/\((\d+)\s*tools\)/i);
                const count = match ? parseInt(match[1], 10) : 0;
                this.refreshSuccessMessage = this.translate.instant('TOOLS.REFRESH_CACHE_SUCCESS', { count });
                setTimeout(() => this.refreshSuccessMessage = '', 4000);
            },
            error: (err) => {
                this.isSubmittingRefresh = false;
                this.refreshErrorMessage = err.error?.message || 'Error al refrescar la caché.';
                setTimeout(() => this.refreshErrorMessage = '', 5000);
            }
        });
    }
}
