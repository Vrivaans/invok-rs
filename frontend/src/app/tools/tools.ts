import { Component, OnInit } from '@angular/core';
import { CommonModule } from '@angular/common';
import { FormBuilder, FormGroup, ReactiveFormsModule, Validators, FormArray, FormsModule } from '@angular/forms';
import { ApiService, ApplyOAuthPresetResponse, OAuthPresetConnectionField, OAuthPresetDetail, OAuthPresetSummary } from '../api.service';
import { Router, RouterModule } from '@angular/router';
import { TranslateModule, TranslateService } from '@ngx-translate/core';

@Component({
  selector: 'app-tools',
  standalone: true,
  imports: [CommonModule, ReactiveFormsModule, RouterModule, FormsModule, TranslateModule],
  templateUrl: './tools.html',
  styleUrl: './tools.scss'
})
export class ToolsComponent implements OnInit {
  batchForm: FormGroup;
  isSubmitting = false;
  successMessage = '';
  errorMessage = '';

  openApiJsonText = '';
  importError = '';
  importSuccessMessage = '';
  hasOpenApiImportPending = false;

  providers: any[] = [];

  // OAuth preset catalog
  oauthPresets: OAuthPresetSummary[] = [];
  filteredOAuthPresets: OAuthPresetSummary[] = [];
  oauthPresetSearch = '';
  selectedOAuthPresetId = '';
  editSelectedOAuthPresetId = '';
  activePresetDetail: OAuthPresetDetail | null = null;
  editActivePresetDetail: OAuthPresetDetail | null = null;
  connectionConfigForm: FormGroup;
  editConnectionConfigForm: FormGroup;
  connectionConfigFieldKeys: string[] = [];
  editConnectionConfigFieldKeys: string[] = [];
  appliedRedirectUri = '';
  editAppliedRedirectUri = '';
  isApplyingPreset = false;
  isApplyingEditPreset = false;
  presetApplyError = '';
  editPresetApplyError = '';
  editConnectionConfigObscured = false;

  // Edit Provider Modal State
  showEditProviderModal = false;
  providerToEdit: any | null = null;
  editProviderForm: FormGroup;
  isEditingProvider = false;
  editProviderError = '';

  constructor(
    private fb: FormBuilder,
    private apiService: ApiService,
    private router: Router,
    private translate: TranslateService
  ) {
    this.batchForm = this.fb.group({
      providerId: [''],
      isCreatingProvider: [true],
      providerName: [''],
      providerCode: [''], // Optional
      baseUrl: [''],
      isExportable: [false],
      authenticationType: ['NONE'],
      apiKeyLocation: ['HEADER'],
      apiKeyName: [''],
      apiKeyValue: [''],

      // Dynamic Auth Fields
      isDynamicAuth: [false],
      dynamicAuthUrl: [''],
      dynamicAuthMethod: ['POST'],
      dynamicAuthPayloadType: ['JSON'],
      dynamicAuthPayloadLocation: ['BODY'],
      dynamicAuthPayload: this.fb.array([]),
      dynamicAuthTokenExtractionPath: [''],
      dynamicAuthInvalidationKeywords: ['invalid_token,token_expired,unauthorized,expired_token'],

      // OAuth2 Fields
      oauth2ClientId: [''],
      oauth2ClientSecret: [''],
      oauth2AuthorizationUrl: [''],
      oauth2TokenUrl: [''],
      oauth2Scopes: [''],
      oauth2RedirectUri: [''],
      oauthPresetId: [''],

      customHeaders: this.fb.array([]),
      // Secondary Auth Fields
      secondaryApiKeyName: [''],
      secondaryApiKeyValue: [''],
      secondaryApiKeyLocation: ['QUERY_PARAMETER'],
      // Array of individual tool endpoints
      endpoints: this.fb.array([])
    });

    this.editProviderForm = this.fb.group({
      name: ['', Validators.required],
      code: [''],
      baseUrl: ['', Validators.required],
      isExportable: [false],
      authenticationType: ['NONE'],
      apiKeyLocation: ['HEADER'],
      apiKeyName: [''],
      apiKeyValue: [''],

      // Dynamic Auth Fields
      isDynamicAuth: [false],
      dynamicAuthUrl: [''],
      dynamicAuthMethod: ['POST'],
      dynamicAuthPayloadType: ['JSON'],
      dynamicAuthPayloadLocation: ['BODY'],
      dynamicAuthPayload: this.fb.array([]),
      dynamicAuthTokenExtractionPath: [''],
      dynamicAuthInvalidationKeywords: ['invalid_token,token_expired,unauthorized,expired_token'],

      // OAuth2 Fields
      oauth2ClientId: [''],
      oauth2ClientSecret: [''],
      oauth2AuthorizationUrl: [''],
      oauth2TokenUrl: [''],
      oauth2Scopes: [''],
      oauth2RedirectUri: [''],
      oauthPresetId: [''],

      secondaryApiKeyName: [''],
      secondaryApiKeyValue: [''],
      secondaryApiKeyLocation: ['QUERY_PARAMETER'],

      customHeaders: this.fb.array([])
    });

    this.connectionConfigForm = this.fb.group({});
    this.editConnectionConfigForm = this.fb.group({});
  }

  ngOnInit(): void {
    this.loadOAuthPresets();
    this.apiService.getApiProviders().subscribe({
      next: (data) => {
        this.providers = data;
      },
      error: (error) => {
        console.error('Error loading API providers', error);
      }
    });
  }

  loadOAuthPresets(): void {
    this.apiService.getOAuthPresets().subscribe({
      next: (data) => {
        this.oauthPresets = data;
        this.refreshFilteredOAuthPresets();
      },
      error: (error) => {
        console.error('Error loading OAuth presets', error);
      }
    });
  }

  refreshFilteredOAuthPresets(): void {
    const query = this.oauthPresetSearch.trim().toLowerCase();
    const source = !query
      ? this.oauthPresets
      : this.oauthPresets.filter(
          (p) =>
            p.displayName.toLowerCase().includes(query) ||
            p.id.toLowerCase().includes(query) ||
            (p.categories || []).some((c) => c.toLowerCase().includes(query))
        );
    this.filteredOAuthPresets = source.slice(0, 100);
  }

  onOAuthPresetSearchChange(): void {
    this.refreshFilteredOAuthPresets();
  }

  onBatchOAuthPresetChange(presetId: string): void {
    this.selectedOAuthPresetId = presetId;
    this.batchForm.patchValue({ oauthPresetId: presetId });
    this.presetApplyError = '';
    if (!presetId) {
      this.activePresetDetail = null;
      this.connectionConfigFieldKeys = [];
      this.connectionConfigForm = this.fb.group({});
      this.appliedRedirectUri = '';
      return;
    }
    this.loadPresetDetail(presetId, false);
  }

  onEditOAuthPresetChange(presetId: string): void {
    this.editSelectedOAuthPresetId = presetId;
    this.editProviderForm.patchValue({ oauthPresetId: presetId });
    this.editPresetApplyError = '';
    if (!presetId) {
      this.editActivePresetDetail = null;
      this.editConnectionConfigFieldKeys = [];
      this.editConnectionConfigForm = this.fb.group({});
      return;
    }
    this.loadPresetDetail(presetId, true);
  }

  private loadPresetDetail(presetId: string, isEdit: boolean): void {
    this.apiService.getOAuthPreset(presetId).subscribe({
      next: (detail) => {
        if (isEdit) {
          this.editActivePresetDetail = detail;
          this.buildConnectionConfigForm(
            detail.connectionConfig || {},
            this.providerToEdit?.oauthConnectionConfig,
            true
          );
          if (!this.hasConnectionConfigFields(detail.connectionConfig)) {
            this.applyEditOAuthPreset();
          }
        } else {
          this.activePresetDetail = detail;
          this.buildConnectionConfigForm(detail.connectionConfig || {}, undefined, false);
          this.suggestFieldsFromPreset(detail);
          if (!this.hasConnectionConfigFields(detail.connectionConfig)) {
            this.applyBatchOAuthPreset();
          }
        }
      },
      error: (err) => {
        const message = err.error?.message || 'Error al cargar el preset OAuth.';
        if (isEdit) {
          this.editPresetApplyError = message;
        } else {
          this.presetApplyError = message;
        }
      }
    });
  }

  private suggestFieldsFromPreset(detail: OAuthPresetDetail): void {
    const patch: Record<string, string> = {};
    if (!this.batchForm.get('providerCode')?.value) {
      patch['providerCode'] = detail.id;
    }
    if (!this.batchForm.get('providerName')?.value) {
      patch['providerName'] = detail.displayName;
    }
    if (!this.batchForm.get('baseUrl')?.value && detail.suggestedBaseUrl) {
      patch['baseUrl'] = detail.suggestedBaseUrl;
    }
    if (Object.keys(patch).length > 0) {
      this.batchForm.patchValue(patch);
    }
  }

  private hasConnectionConfigFields(schema: Record<string, OAuthPresetConnectionField> | undefined): boolean {
    return !!schema && Object.keys(schema).length > 0;
  }

  buildConnectionConfigForm(
    schema: Record<string, OAuthPresetConnectionField>,
    existingValues?: Record<string, string>,
    isEdit = false
  ): void {
    const controls: Record<string, unknown[]> = {};
    const keys = Object.keys(schema || {});
    if (isEdit) {
      this.editConnectionConfigFieldKeys = keys;
      this.editConnectionConfigObscured = false;
    } else {
      this.connectionConfigFieldKeys = keys;
    }

    for (const key of keys) {
      const field = schema[key];
      const existing = existingValues?.[key];
      const isObscured = existing === 'generic_text';
      if (isEdit && isObscured) {
        this.editConnectionConfigObscured = true;
      }
      const initial = isObscured ? '' : (existing ?? (field.example != null ? String(field.example) : ''));
      const validators = field.required ? [Validators.required] : [];
      controls[key] = [initial, validators];
    }

    const form = this.fb.group(controls);
    if (isEdit) {
      this.editConnectionConfigForm = form;
    } else {
      this.connectionConfigForm = form;
    }
  }

  getConnectionConfigField(key: string, isEdit: boolean): OAuthPresetConnectionField | undefined {
    const schema = isEdit
      ? this.editActivePresetDetail?.connectionConfig
      : this.activePresetDetail?.connectionConfig;
    return schema?.[key];
  }

  applyBatchOAuthPreset(): void {
    if (!this.selectedOAuthPresetId) {
      return;
    }
    this.isApplyingPreset = true;
    this.presetApplyError = '';
    this.apiService
      .applyOAuthPreset(this.selectedOAuthPresetId, this.buildApplyRequest(false))
      .subscribe({
        next: (response) => this.patchFormFromApplyResponse(response, false),
        error: (err) => {
          this.isApplyingPreset = false;
          this.presetApplyError = err.error?.message || 'No se pudo aplicar el preset OAuth.';
        }
      });
  }

  applyEditOAuthPreset(): void {
    if (!this.editSelectedOAuthPresetId) {
      return;
    }
    this.isApplyingEditPreset = true;
    this.editPresetApplyError = '';
    this.apiService
      .applyOAuthPreset(this.editSelectedOAuthPresetId, this.buildApplyRequest(true))
      .subscribe({
        next: (response) => this.patchFormFromApplyResponse(response, true),
        error: (err) => {
          this.isApplyingEditPreset = false;
          this.editPresetApplyError = err.error?.message || 'No se pudo aplicar el preset OAuth.';
        }
      });
  }

  private buildApplyRequest(isEdit: boolean) {
    const form = isEdit ? this.editProviderForm : this.batchForm;
    const configForm = isEdit ? this.editConnectionConfigForm : this.connectionConfigForm;
    return {
      connectionConfig: this.extractConnectionConfigValues(configForm),
      providerCode: form.get('providerCode')?.value || form.get('code')?.value || undefined,
      providerName: form.get('providerName')?.value || form.get('name')?.value || undefined,
      baseUrl: form.get('baseUrl')?.value || undefined
    };
  }

  private extractConnectionConfigValues(form: FormGroup): Record<string, string> {
    const result: Record<string, string> = {};
    for (const [key, value] of Object.entries(form.value as Record<string, string>)) {
      if (value != null && String(value).trim() !== '') {
        result[key] = String(value).trim();
      }
    }
    return result;
  }

  private patchFormFromApplyResponse(response: ApplyOAuthPresetResponse, isEdit: boolean): void {
    const target = isEdit ? this.editProviderForm : this.batchForm;
    const patch: Record<string, string> = {
      oauthPresetId: response.oauthPresetId,
      oauth2AuthorizationUrl: response.oauth2AuthorizationUrl || '',
      oauth2TokenUrl: response.oauth2TokenUrl || '',
      oauth2Scopes: response.oauth2Scopes || '',
      oauth2RedirectUri: response.oauth2RedirectUri || ''
    };
    if (response.baseUrl && !target.get('baseUrl')?.value) {
      patch['baseUrl'] = response.baseUrl;
    }
    target.patchValue(patch);

    if (isEdit) {
      this.editAppliedRedirectUri = response.oauth2RedirectUri || '';
      this.isApplyingEditPreset = false;
    } else {
      this.appliedRedirectUri = response.oauth2RedirectUri || '';
      this.isApplyingPreset = false;
    }
  }

  getDisplayRedirectUri(isEdit: boolean): string {
    const form = isEdit ? this.editProviderForm : this.batchForm;
    const code = isEdit ? form.get('code')?.value : form.get('providerCode')?.value;
    if (code) {
      return this.computeRedirectUri(code);
    }
    return form.get('oauth2RedirectUri')?.value || this.computeRedirectUri(undefined);
  }

  private computeRedirectUri(providerCode: string | undefined): string {
    if (!providerCode) {
      return `http://localhost:8080/api/oauth2/callback/<tu-codigo>`;
    }
    return `${window.location.origin.replace(':4200', ':8080')}/api/oauth2/callback/${providerCode}`;
  }

  private buildOAuthConnectionConfigPayload(form: FormGroup): Record<string, string> | undefined {
    const values = this.extractConnectionConfigValues(form);
    return Object.keys(values).length > 0 ? values : undefined;
  }

  get endpoints() {
    return this.batchForm.get('endpoints') as FormArray;
  }

  getParameters(endpointIndex: number) {
    return this.endpoints.at(endpointIndex).get('parameters') as FormArray;
  }

  addEndpoint(data?: any) {
    const endpointForm = this.fb.group({
      name: [data?.name || '', Validators.required],
      code: [data?.code || ''],
      description: [data?.description || '', Validators.required],
      endpointPath: [data?.endpointPath || '', Validators.required],
      httpMethod: [data?.httpMethod || 'GET', Validators.required],
      enabled: [data?.enabled !== undefined ? data.enabled : true],
      parameters: this.fb.array([]),
      bodyPayloadTemplate: [data?.bodyPayloadTemplate || '']
    });

    if (data && data.parameters) {
      const paramArray = endpointForm.get('parameters') as FormArray;
      data.parameters.forEach((p: any) => {
        paramArray.push(this.fb.group({
          name: [p.name, Validators.required],
          type: [p.type, Validators.required],
          description: [p.description || '', Validators.required],
          required: [p.required !== undefined ? p.required : true],
          defaultValue: [p.defaultValue || '']
        }));
      });
    }

    this.endpoints.push(endpointForm);
  }

  removeEndpoint(index: number) {
    this.endpoints.removeAt(index);
  }

  addParameter(endpointIndex: number) {
    const parameterForm = this.fb.group({
      name: ['', Validators.required],
      type: ['STRING', Validators.required],
      description: ['', Validators.required],
      required: [true],
      defaultValue: ['']
    });
    this.getParameters(endpointIndex).push(parameterForm);
  }

  removeParameter(endpointIndex: number, paramIndex: number) {
    this.getParameters(endpointIndex).removeAt(paramIndex);
  }

  get customHeaders() {
    return this.batchForm.get('customHeaders') as FormArray;
  }

  addCustomHeader() {
    this.customHeaders.push(this.fb.group({
      key: ['', Validators.required],
      value: ['', Validators.required]
    }));
  }

  removeCustomHeader(index: number) {
    this.customHeaders.removeAt(index);
  }

  get editCustomHeaders() {
    return this.editProviderForm.get('customHeaders') as FormArray;
  }

  addEditCustomHeader() {
    this.editCustomHeaders.push(this.fb.group({
      key: ['', Validators.required],
      value: ['', Validators.required]
    }));
  }

  removeEditCustomHeader(index: number) {
    this.editCustomHeaders.removeAt(index);
  }

  get dynamicAuthPayload() {
    return this.batchForm.get('dynamicAuthPayload') as FormArray;
  }

  addDynamicAuthPayload() {
    this.dynamicAuthPayload.push(this.fb.group({
      key: ['', Validators.required],
      value: ['', Validators.required]
    }));
  }

  removeDynamicAuthPayload(index: number) {
    this.dynamicAuthPayload.removeAt(index);
  }

  get editDynamicAuthPayload() {
    return this.editProviderForm.get('dynamicAuthPayload') as FormArray;
  }

  addEditDynamicAuthPayload() {
    this.editDynamicAuthPayload.push(this.fb.group({
      key: ['', Validators.required],
      value: ['', Validators.required]
    }));
  }

  removeEditDynamicAuthPayload(index: number) {
    this.editDynamicAuthPayload.removeAt(index);
  }

  // --- Provider Edit Logic ---
  openEditProviderModal() {
    const selectedId = this.batchForm.get('providerId')?.value;
    if (!selectedId) return;

    const provider = this.providers.find(p => p.id == selectedId);
    if (!provider) return;

    this.providerToEdit = provider;
    this.editProviderForm.patchValue({
      name: provider.name,
      code: provider.code,
      baseUrl: provider.baseUrl,
      isExportable: provider.isExportable || false,
      authenticationType: provider.authenticationType,
      apiKeyLocation: provider.apiKeyLocation,
      apiKeyName: provider.apiKeyName,
      apiKeyValue: '',
      isDynamicAuth: provider.isDynamicAuth || false,
      dynamicAuthUrl: provider.dynamicAuthUrl || '',
      dynamicAuthMethod: provider.dynamicAuthMethod || 'POST',
      dynamicAuthPayloadType: provider.dynamicAuthPayloadType || 'JSON',
      dynamicAuthPayloadLocation: provider.dynamicAuthPayloadLocation || 'BODY',
      dynamicAuthTokenExtractionPath: provider.dynamicAuthTokenExtractionPath || '',
      dynamicAuthInvalidationKeywords: provider.dynamicAuthInvalidationKeywords || 'invalid_token,token_expired,unauthorized,expired_token',
      oauth2ClientId: provider.oauth2ClientId || '',
      oauth2ClientSecret: '',
      oauth2AuthorizationUrl: provider.oauth2AuthorizationUrl || '',
      oauth2TokenUrl: provider.oauth2TokenUrl || '',
      oauth2Scopes: provider.oauth2Scopes || '',
      oauth2RedirectUri: provider.oauth2RedirectUri || '',
      oauthPresetId: provider.oauthPresetId || '',
      secondaryApiKeyName: provider.secondaryApiKeyName || '',
      secondaryApiKeyValue: '',
      secondaryApiKeyLocation: provider.secondaryApiKeyLocation || 'QUERY_PARAMETER'
    });

    this.editCustomHeaders.clear();
    if (provider.customHeaders) {
      Object.keys(provider.customHeaders).forEach(k => {
        this.editCustomHeaders.push(this.fb.group({
          key: [k, Validators.required],
          value: [provider.customHeaders[k], Validators.required]
        }));
      });
    }

    this.editDynamicAuthPayload.clear();
    if (provider.dynamicAuthPayload) {
      try {
        const payloadObj = JSON.parse(provider.dynamicAuthPayload);
        Object.keys(payloadObj).forEach(k => {
          this.editDynamicAuthPayload.push(this.fb.group({
            key: [k, Validators.required],
            value: [payloadObj[k], Validators.required]
          }));
        });
      } catch (e) {
        console.error('Error parsing dynamic payload', e);
      }
    }

    this.editAppliedRedirectUri = provider.oauth2RedirectUri || '';
    this.editPresetApplyError = '';
    this.editSelectedOAuthPresetId = provider.oauthPresetId || '';
    if (provider.oauthPresetId) {
      this.loadPresetDetail(provider.oauthPresetId, true);
    } else {
      this.editActivePresetDetail = null;
      this.editConnectionConfigFieldKeys = [];
      this.editConnectionConfigForm = this.fb.group({});
    }

    this.showEditProviderModal = true;
  }

  closeEditProviderModal() {
    this.showEditProviderModal = false;
    this.providerToEdit = null;
    this.editProviderForm.reset();
    this.editProviderError = '';
    this.isEditingProvider = false;
    this.editSelectedOAuthPresetId = '';
    this.editActivePresetDetail = null;
    this.editConnectionConfigFieldKeys = [];
    this.editConnectionConfigForm = this.fb.group({});
    this.editAppliedRedirectUri = '';
    this.editPresetApplyError = '';
    this.editConnectionConfigObscured = false;
  }

  saveProviderChanges() {
    if (this.editProviderForm.invalid || !this.providerToEdit) {
      this.editProviderForm.markAllAsTouched();
      return;
    }

    this.isEditingProvider = true;
    this.editProviderError = '';

    let dynamicPayloadStr = '';
    if (this.editProviderForm.value.isDynamicAuth) {
      const payloadObj = this.editDynamicAuthPayload.value.reduce((acc: any, curr: any) => {
        if (curr.key && curr.value) acc[curr.key] = curr.value;
        return acc;
      }, {});
      if (Object.keys(payloadObj).length > 0) {
        dynamicPayloadStr = JSON.stringify(payloadObj);
      }
    }

    const payload = {
      ...this.editProviderForm.value,
      dynamicAuthPayload: dynamicPayloadStr,
      customHeaders: this.editCustomHeaders.value.reduce((acc: any, curr: any) => {
        if (curr.key && curr.value) acc[curr.key] = curr.value;
        return acc;
      }, {}),
      secondaryApiKeyName: this.editProviderForm.value.secondaryApiKeyName,
      secondaryApiKeyValue: this.editProviderForm.value.secondaryApiKeyValue,
      secondaryApiKeyLocation: this.editProviderForm.value.secondaryApiKeyLocation,
      isExportable: this.editProviderForm.value.isExportable,
      isOauth2: this.editProviderForm.value.authenticationType === 'OAUTH2_AUTHORIZATION_CODE',
      oauthPresetId: this.editSelectedOAuthPresetId || this.editProviderForm.value.oauthPresetId || null,
      oauthConnectionConfig: this.buildOAuthConnectionConfigPayload(this.editConnectionConfigForm),
      oauth2RedirectUri: this.getDisplayRedirectUri(true)
    };

    this.apiService.updateApiProvider(this.providerToEdit.id, payload).subscribe({
      next: (updatedProvider) => {
        this.isEditingProvider = false;
        this.ngOnInit(); // Refresh provider list
        this.closeEditProviderModal();
      },
      error: (err) => {
        this.isEditingProvider = false;
        this.editProviderError = err.error?.message || 'Error al actualizar el proveedor.';
        console.error('Error updating provider', err);
      }
    });
  }

  importOpenApi() {
    this.importError = '';
    this.importSuccessMessage = '';
    this.hasOpenApiImportPending = false;

    const payload = this.openApiJsonText.trim();
    if (!payload) {
      this.importError = 'Pega un JSON o YAML válido primero.';
      return;
    }

    this.isSubmitting = true;
    this.apiService.importProviders(payload).subscribe({
      next: () => {
        this.isSubmitting = false;
        this.importSuccessMessage = this.translate.instant('TOOLS.IMPORT_SUCCESS_INVOK');
        this.openApiJsonText = '';
        setTimeout(() => this.router.navigate(['/home']), 1500);
      },
      error: (err) => {
        this.isSubmitting = false;
        this.importError = err.error?.message || this.translate.instant('TOOLS.IMPORT_ERROR_INVOK');
        console.error('Error importing providers/tools', err);
      }
    });
  }



  onSubmit() {
    if (this.batchForm.invalid || this.endpoints.length === 0) {
      this.batchForm.markAllAsTouched();
      this.errorMessage = 'Por favor, revise que todos los campos requeridos estén completos y que haya al menos un endpoint.';
      return;
    }

    this.isSubmitting = true;
    this.successMessage = '';
    this.errorMessage = '';

    const formValue = this.batchForm.value;

    if (formValue.isCreatingProvider) {
      if (!formValue.providerName || !formValue.baseUrl) {
        this.errorMessage = this.getMissingNewProviderMessage();
        this.isSubmitting = false;
        return;
      }

      const providerPayload = {
        name: formValue.providerName,
        code: formValue.providerCode,
        baseUrl: formValue.baseUrl,
        isExportable: formValue.isExportable,
        authenticationType: formValue.authenticationType,
        apiKeyLocation: formValue.apiKeyLocation,
        apiKeyName: formValue.apiKeyName,
        apiKeyValue: formValue.apiKeyValue,
        isDynamicAuth: formValue.isDynamicAuth,
        dynamicAuthUrl: formValue.dynamicAuthUrl,
        dynamicAuthMethod: formValue.dynamicAuthMethod,
        dynamicAuthPayloadType: formValue.dynamicAuthPayloadType,
        dynamicAuthPayloadLocation: formValue.dynamicAuthPayloadLocation,
        dynamicAuthPayload: (() => {
          if (!formValue.isDynamicAuth) return '';
          const pObj = formValue.dynamicAuthPayload.reduce((acc: any, curr: any) => {
            if (curr.key && curr.value) acc[curr.key] = curr.value;
            return acc;
          }, {});
          return Object.keys(pObj).length > 0 ? JSON.stringify(pObj) : '';
        })(),
        dynamicAuthTokenExtractionPath: formValue.dynamicAuthTokenExtractionPath,
        dynamicAuthInvalidationKeywords: formValue.dynamicAuthInvalidationKeywords,
        // OAuth2
        isOauth2: formValue.authenticationType === 'OAUTH2_AUTHORIZATION_CODE',
        oauth2ClientId: formValue.oauth2ClientId,
        oauth2ClientSecret: formValue.oauth2ClientSecret,
        oauth2AuthorizationUrl: formValue.oauth2AuthorizationUrl,
        oauth2TokenUrl: formValue.oauth2TokenUrl,
        oauth2Scopes: formValue.oauth2Scopes,
        oauthPresetId: this.selectedOAuthPresetId || formValue.oauthPresetId || null,
        oauthConnectionConfig: this.buildOAuthConnectionConfigPayload(this.connectionConfigForm),
        oauth2RedirectUri:
          formValue.authenticationType === 'OAUTH2_AUTHORIZATION_CODE'
            ? this.getDisplayRedirectUri(false)
            : '',
        customHeaders: formValue.customHeaders.reduce((acc: any, curr: any) => {
          if (curr.key && curr.value) acc[curr.key] = curr.value;
          return acc;
        }, {}),
        secondaryApiKeyName: formValue.secondaryApiKeyName,
        secondaryApiKeyValue: formValue.secondaryApiKeyValue,
        secondaryApiKeyLocation: formValue.secondaryApiKeyLocation
      };

      this.apiService.createApiProvider(providerPayload).subscribe({
        next: (providerResponse) => {
          this.executeBatchCreation(providerResponse.id, formValue.endpoints, true);
        },
        error: (error) => {
          this.isSubmitting = false;
          if (error.error?.message) {
            this.errorMessage = error.error.message;
          } else {
            this.errorMessage = 'Hubo un error al crear el proveedor base.';
          }
          console.error('Error creating provider', error);
        }
      });
    } else {
      if (!formValue.providerId) {
        this.errorMessage = this.getMissingExistingProviderMessage();
        this.isSubmitting = false;
        return;
      }
      this.executeBatchCreation(formValue.providerId, formValue.endpoints, false);
    }
  }

  private executeBatchCreation(providerId: number | string, endpointsData: any[], isNewProvider: boolean) {
    const apiToolsToCreate: any[] = endpointsData.map((ep: any) => ({
      ...ep,
      providerId: Number(providerId)
    }));

    this.apiService.createApiToolsBatch(apiToolsToCreate).subscribe({
      next: () => {
        this.isSubmitting = false;
        if (isNewProvider) {
          this.successMessage = this.translate.instant('TOOLS.BATCH_SUCCESS_NEW', { count: apiToolsToCreate.length });
        } else {
          this.successMessage = this.translate.instant('TOOLS.BATCH_SUCCESS_EXISTING', { count: apiToolsToCreate.length });
        }

        // Clear the form
        this.batchForm.reset({ authenticationType: 'NONE', apiKeyLocation: 'HEADER', isCreatingProvider: true, isExportable: false, isDynamicAuth: false, dynamicAuthMethod: 'POST', dynamicAuthPayloadType: 'JSON', dynamicAuthPayloadLocation: 'BODY', dynamicAuthInvalidationKeywords: 'invalid_token,token_expired,unauthorized,expired_token' });
        this.customHeaders.clear();
        this.dynamicAuthPayload.clear();
        this.selectedOAuthPresetId = '';
        this.activePresetDetail = null;
        this.connectionConfigFieldKeys = [];
        this.connectionConfigForm = this.fb.group({});
        this.appliedRedirectUri = '';
        this.presetApplyError = '';
        this.oauthPresetSearch = '';
        this.refreshFilteredOAuthPresets();
        while (this.endpoints.length !== 0) {
          this.endpoints.removeAt(0);
        }
        this.hasOpenApiImportPending = false;
        setTimeout(() => this.router.navigate(['/home']), 1500);
      },
      error: (error) => {
        this.isSubmitting = false;
        if (error.error?.message) {
          this.errorMessage = error.error.message;
        } else {
          this.errorMessage = 'Hubo un error al guardar el lote de herramientas.';
        }
        console.error('Error batch creating tools', error);
      }
    });
  }

  private isAbsoluteUrl(url: string | undefined): boolean {
    return !!url && /^https?:\/\//i.test(url);
  }

  private getMissingNewProviderMessage(): string {
    return this.hasOpenApiImportPending
      ? this.translate.instant('TOOLS.OPENAPI_PROVIDER_REQUIRED')
      : 'Debe indicar el nombre y la URL base del nuevo proveedor.';
  }

  private getMissingExistingProviderMessage(): string {
    return this.hasOpenApiImportPending
      ? this.translate.instant('TOOLS.OPENAPI_EXISTING_PROVIDER_REQUIRED')
      : 'Debe seleccionar un proveedor existente o crear uno nuevo.';
  }
}
