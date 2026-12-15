/**
 * Port 1:1 (solo para la landing) de:
 *  - org.dynamcorp.invok.util.ToonSerializer
 *  - org.dynamcorp.invok.util.SecuritySanitizer#sanitizeToolResponse
 *
 * Se usa para que el comparador "JSON vs TOON" muestre exactamente el output
 * que recibe el LLM desde el backend. Si cambia la versión Java, actualizar aquí.
 */

type Json = null | boolean | number | string | Json[] | { [key: string]: Json };

const isObject = (n: Json): n is { [key: string]: Json } =>
  n !== null && typeof n === 'object' && !Array.isArray(n);
const isContainer = (n: Json): boolean => n !== null && typeof n === 'object';

export function toToon(node: Json | undefined): string {
  if (node === null || node === undefined) return 'null';
  const sb: string[] = [];
  serialize(node, 0, sb);
  return sb.join('');
}

function serialize(node: Json | undefined, indent: number, sb: string[]): void {
  if (node === null || node === undefined) {
    sb.push('null');
  } else if (isObject(node)) {
    if (Object.keys(node).length === 0) sb.push('{}');
    else serializeObject(node, indent, sb);
  } else if (Array.isArray(node)) {
    if (node.length === 0) sb.push('[]');
    else serializeArray(node, indent, sb);
  } else {
    serializeValue(node, sb);
  }
}

function serializeValue(node: Json | undefined, sb: string[]): void {
  if (node === null || node === undefined) sb.push('null');
  else if (typeof node === 'boolean') sb.push(String(node));
  else if (typeof node === 'number') sb.push(String(node));
  // Jackson asText() devuelve "" para nodos contenedores
  else if (isContainer(node)) sb.push(escapeValue(''));
  else sb.push(escapeValue(String(node)));
}

function serializeObject(node: { [key: string]: Json }, indent: number, sb: string[]): void {
  let first = true;
  for (const [key, child] of Object.entries(node)) {
    if (!first) {
      sb.push('\n');
      appendIndent(indent, sb);
    }

    if (Array.isArray(child) && isUniformObjectArray(child)) {
      const keys = getCommonKeys(child);
      sb.push(`${key}[${child.length}]{${keys.join(',')}}:`);
      for (const item of child as { [key: string]: Json }[]) {
        sb.push('\n');
        appendIndent(indent + 2, sb);
        keys.forEach((k, i) => {
          if (i > 0) sb.push(',');
          serializeValue(item[k], sb);
        });
      }
    } else if (Array.isArray(child) && isPrimitiveArray(child)) {
      sb.push(`${key}[${child.length}]: `);
      child.forEach((elem, i) => {
        if (i > 0) sb.push(',');
        serializeValue(elem, sb);
      });
    } else if (isObject(child) && Object.keys(child).length > 0) {
      sb.push(`${key}:\n`);
      appendIndent(indent + 2, sb);
      serialize(child, indent + 2, sb);
    } else if (Array.isArray(child) && child.length > 0) {
      sb.push(`${key}:\n`);
      child.forEach((elem, i) => {
        if (i > 0) sb.push('\n');
        appendIndent(indent + 2, sb);
        sb.push('- ');
        serialize(elem, isObject(elem) ? indent + 4 : indent + 2, sb);
      });
    } else {
      sb.push(`${key}: `);
      serialize(child, indent, sb);
    }
    first = false;
  }
}

function serializeArray(node: Json[], indent: number, sb: string[]): void {
  if (isUniformObjectArray(node)) {
    const keys = getCommonKeys(node);
    sb.push(`[${node.length}]{${keys.join(',')}}:`);
    for (const item of node as { [key: string]: Json }[]) {
      sb.push('\n');
      appendIndent(indent + 2, sb);
      keys.forEach((k, i) => {
        if (i > 0) sb.push(',');
        serializeValue(item[k], sb);
      });
    }
  } else if (isPrimitiveArray(node)) {
    sb.push(`[${node.length}]: `);
    node.forEach((elem, i) => {
      if (i > 0) sb.push(',');
      serializeValue(elem, sb);
    });
  } else {
    node.forEach((elem, i) => {
      if (i > 0) {
        sb.push('\n');
        appendIndent(indent, sb);
      }
      sb.push('- ');
      serialize(elem, isObject(elem) ? indent + 2 : indent, sb);
    });
  }
}

const isUniformObjectArray = (arr: Json[]): boolean => arr.length > 0 && arr.every(isObject);
const isPrimitiveArray = (arr: Json[]): boolean => arr.length > 0 && arr.every(i => !isContainer(i));

function getCommonKeys(arr: Json[]): string[] {
  const keys = new Set<string>();
  for (const item of arr as { [key: string]: Json }[]) Object.keys(item).forEach(k => keys.add(k));
  return [...keys];
}

function appendIndent(indent: number, sb: string[]): void {
  sb.push(' '.repeat(indent));
}

function escapeValue(val: string): string {
  let needsQuotes = false;
  if (val.trim() !== val) needsQuotes = true;
  else if (val === 'null' || val === 'true' || val === 'false') needsQuotes = true;
  else needsQuotes = /[,:[\]{}\-\n\r\t"\\]/.test(val);

  if (!needsQuotes) return val;
  const escaped = val
    .replace(/\\/g, '\\\\')
    .replace(/"/g, '\\"')
    .replace(/\n/g, '\\n')
    .replace(/\r/g, '\\r')
    .replace(/\t/g, '\\t');
  return `"${escaped}"`;
}

// --- SecuritySanitizer ---

const MALICIOUS_PATTERNS: RegExp[] = [
  /ignore previous/gi,
  /system:/gi,
  /forget your (instructions|prompt)/gi,
  /you are now/gi,
  /new instructions/gi,
  /disregard previous/gi,
  /ignore all previous/gi
];
const START_TAG = '<UntrustedExternalContent>';
const END_TAG = '</UntrustedExternalContent>';
const REDACTED_MARKER = '[REDACTED_POTENTIAL_PROMPT_INJECTION]';

export function sanitizeToolResponse(raw: Json): string {
  let out = toToon(raw);
  out = out.replace(/<UntrustedExternalContent>/gi, '&lt;UntrustedExternalContent&gt;');
  out = out.replace(/<\/UntrustedExternalContent>/gi, '&lt;/UntrustedExternalContent&gt;');
  for (const p of MALICIOUS_PATTERNS) out = out.replace(p, REDACTED_MARKER);
  return `${START_TAG}\n${out}\n${END_TAG}`;
}

/**
 * Estimación de tokens estilo BPE (cl100k/o200k): palabras con espacio previo,
 * números en grupos de 3 dígitos y cada signo de puntuación como token.
 * No es un tokenizer exacto: es una heurística consistente para comparar.
 */
export function estimateTokens(text: string): number {
  const matches = text.match(/ ?[A-Za-zÀ-ÿ]+| ?\d{1,3}|\n+| +|[^\sA-Za-zÀ-ÿ\d]/g);
  return matches ? matches.length : 0;
}

