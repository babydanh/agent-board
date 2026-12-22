/**
 * Generate rust/crates/pa-protocol/src/messages.rs (and the round-trip test samples)
 * from core/asyncapi.yaml.
 *
 * The schema is parsed with @asyncapi/parser, which dereferences every $ref and tags
 * each schema object with `x-parser-schema-id` (the component name, or
 * `<anonymous-schema-N>`). Named schemas keep their name in Rust; inline schemas are
 * named after their owner and field.
 *
 * Mapping (design §6 of openspec change server-rust-axum-tauri):
 *  - object with properties -> struct, deny_unknown_fields when additionalProperties is false
 *  - optional field -> Option<T> + skip_serializing_if
 *  - nullable field (type [T, null] or oneOf [T, {type: null}]) -> Option<T>; optional and
 *    nullable -> Option<Option<T>> via serde_with double_option, so explicit null round-trips
 *  - string enum / string const -> enum; integer const -> ConstInt<N>; integer enum -> i64
 *    checked by validate()
 *  - schema-valued additionalProperties -> BTreeMap<String, T>; free-form object -> JSON map
 *  - anyOf/oneOf -> untagged enum (string-enum unions are merged into one enum)
 *  - ServerMessage / ClientMessage -> #[serde(tag = "type")] enums
 *  - maxLength / maxItems / maximum -> a validate() method per type
 *
 * Unsupported schema shapes throw, so a schema change never generates wrong Rust silently.
 * Output is formatted with rustfmt (run inside rust/ so rust-toolchain.toml applies).
 */

import { Parser } from '@asyncapi/parser';
import { execFileSync } from 'child_process';
import * as fs from 'fs';
import * as path from 'path';

const REPO_ROOT = path.resolve(__dirname, '..');
const YAML_PATH = path.join(REPO_ROOT, 'core', 'asyncapi.yaml');
const RUST_DIR = path.join(REPO_ROOT, 'rust');
const CRATE_DIR = path.join(RUST_DIR, 'crates', 'pa-protocol');
const MESSAGES_PATH = path.join(CRATE_DIR, 'src', 'messages.rs');
const SAMPLES_PATH = path.join(CRATE_DIR, 'tests', 'samples', 'mod.rs');

const BANNER =
  '// AUTO-GENERATED FROM core/asyncapi.yaml by scripts/generate-rust-messages.ts. DO NOT EDIT.\n' +
  '// Run `npm run asyncapi:generate:rust` to regenerate.\n';

interface Schema {
  type?: string | string[];
  properties?: Record<string, Schema>;
  required?: string[];
  additionalProperties?: boolean | Schema;
  items?: Schema;
  prefixItems?: Schema[];
  oneOf?: Schema[];
  anyOf?: Schema[];
  enum?: unknown[];
  const?: unknown;
  description?: string;
  format?: string;
  pattern?: string;
  minLength?: number;
  maxLength?: number;
  minItems?: number;
  maxItems?: number;
  minimum?: number;
  maximum?: number;
  'x-parser-schema-id'?: string;
}

const RUST_KEYWORDS = new Set(
  (
    'as async await break const continue crate dyn else enum extern false fn for if impl in let ' +
    'loop match mod move mut pub ref return self Self static struct super trait true type unsafe ' +
    'use where while abstract become box do final macro override priv typeof unsized virtual ' +
    'yield try gen'
  ).split(' '),
);

const DERIVES = '#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]';
const ENUM_DERIVES = '#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]';
const FENCE = '```';

function fail(message: string): never {
  throw new Error('[generate-rust-messages] ' + message);
}

function schemaName(s: Schema): string | undefined {
  const id = s['x-parser-schema-id'];
  return id && !id.startsWith('<') ? id : undefined;
}

function hasConst(s: Schema): boolean {
  return Object.prototype.hasOwnProperty.call(s, 'const');
}

/** Words of an identifier or enum value: camelCase, snake_case and kebab-case all split. */
function words(text: string): string[] {
  return text
    .replace(/([a-z0-9])([A-Z])/g, '$1 $2')
    .replace(/([A-Z]+)([A-Z][a-z])/g, '$1 $2')
    .split(/[^A-Za-z0-9]+/)
    .filter((w) => w.length > 0);
}

function pascal(text: string): string {
  return words(text)
    .map((w) => w[0].toUpperCase() + w.slice(1).toLowerCase())
    .join('');
}

function fieldIdent(name: string): string {
  const ident = words(name)
    .map((w) => w.toLowerCase())
    .join('_');
  if (!/^[a-z_][a-z0-9_]*$/.test(ident)) fail('cannot map field name ' + name);
  if (ident === 'self' || ident === 'super' || ident === 'crate') return ident + '_';
  return RUST_KEYWORDS.has(ident) ? 'r#' + ident : ident;
}

function variantIdent(value: string): string {
  // Values such as "7d" start with a digit, which a Rust identifier cannot.
  const ident = /^[0-9]/.test(value) ? 'V' + pascal(value) : pascal(value);
  if (!/^[A-Z][A-Za-z0-9]*$/.test(ident)) fail('cannot map enum value ' + JSON.stringify(value));
  return ident === 'Self' ? 'Self_' : ident;
}

function rustString(text: string): string {
  return JSON.stringify(text);
}

/**
 * Doc comment lines. Lines are trimmed (markdown indentation would turn into doctests)
 * and code fences are marked as text for the same reason.
 */
function docLines(description: string | undefined): string[] {
  if (!description) return [];
  return description
    .trim()
    .split('\n')
    .map((line) => line.trim())
    .map((line) => (line.startsWith(FENCE) ? FENCE + 'text' : line))
    .map((line) => (line ? '/// ' + line : '///'));
}

/** Splits a nullable schema into its non-null part. */
function splitNull(s: Schema): { inner: Schema; nullable: boolean } {
  if (Array.isArray(s.type)) {
    const rest = s.type.filter((t) => t !== 'null');
    if (rest.length !== 1) fail('unsupported type list ' + JSON.stringify(s.type));
    return { inner: { ...s, type: rest[0] }, nullable: rest.length !== s.type.length };
  }
  const alts = s.oneOf ?? s.anyOf;
  if (!alts || !alts.some((a) => a.type === 'null')) return { inner: s, nullable: false };
  const rest = alts.filter((a) => a.type !== 'null');
  if (rest.length === 1) return { inner: rest[0], nullable: true };
  return { inner: { ...s, oneOf: rest, anyOf: undefined }, nullable: true };
}

function isStringEnum(s: Schema): boolean {
  if (hasConst(s)) return typeof s.const === 'string';
  return Array.isArray(s.enum) && s.enum.every((v) => typeof v === 'string');
}

function enumValues(s: Schema): string[] {
  return (hasConst(s) ? [s.const] : (s.enum ?? [])) as string[];
}

function floatLiteral(n: number): string {
  return Number.isInteger(n) ? n.toFixed(1) : String(n);
}

interface UnionVariant {
  ident: string;
  ty: string;
  branches: Schema[];
}

/** Builds Rust definitions on demand while walking the schema. */
class RustModel {
  private readonly taken = new Set<string>();
  private readonly byObject = new Map<Schema, string>();
  private readonly inProgress = new Set<Schema>();
  /** Named types whose validate() checks something. */
  private readonly checked = new Set<string>();
  readonly defs: string[] = [];

  constructor(componentNames: string[]) {
    for (const name of componentNames) this.taken.add(name);
  }

  private uniqueName(hint: string): string {
    let name = hint;
    for (let i = 2; this.taken.has(name); i++) name = hint + i;
    this.taken.add(name);
    return name;
  }

  /** Name for a definition: the component name, else a unique name from the hint. */
  private nameFor(s: Schema, hint: string): string {
    return schemaName(s) ?? this.uniqueName(hint);
  }

  /** Rust type for a possibly-nullable schema (nullable -> Option<T>). */
  typeOf(s: Schema, hint: string): string {
    const { inner, nullable } = splitNull(s);
    const ty = this.innerType(inner, hint);
    return nullable ? 'Option<' + ty + '>' : ty;
  }

  private innerType(s: Schema, hint: string): string {
    if (hasConst(s)) return this.constType(s, hint);
    if (s.enum) return this.enumType(s, hint);
    const alts = s.oneOf ?? s.anyOf;
    if (alts) return this.unionType(s, alts, hint);
    switch (s.type) {
      case 'string':
        return 'String';
      case 'integer':
        return 'i64';
      case 'number':
        return 'f64';
      case 'boolean':
        return 'bool';
      case 'array':
        return this.arrayType(s, hint);
      case 'object':
        return this.objectType(s, hint);
      case undefined:
        return 'serde_json::Value';
      default:
        return fail('unsupported type ' + String(s.type) + ' at ' + hint);
    }
  }

  private constType(s: Schema, hint: string): string {
    if (typeof s.const === 'string') return this.stringEnum(s, [s.const], hint);
    if (Number.isInteger(s.const)) return 'crate::ConstInt<' + String(s.const) + '>';
    return fail('unsupported const ' + JSON.stringify(s.const) + ' at ' + hint);
  }

  private enumType(s: Schema, hint: string): string {
    if (isStringEnum(s)) return this.stringEnum(s, enumValues(s), hint);
    if (s.type === 'integer' && s.enum?.every((v) => Number.isInteger(v))) return 'i64';
    return fail('unsupported enum at ' + hint);
  }

  private stringEnum(s: Schema, values: string[], hint: string): string {
    const cached = this.byObject.get(s);
    if (cached) return cached;
    const name = this.nameFor(s, hint);
    this.byObject.set(s, name);
    const idents = values.map(variantIdent);
    if (new Set(idents).size !== idents.length) fail('enum values collide in ' + name);
    const body = values.map(
      (v, i) => '#[serde(rename = ' + rustString(v) + ')]\n' + idents[i] + ',',
    );
    this.defs.push(
      [...docLines(s.description), ENUM_DERIVES, 'pub enum ' + name + ' {', ...body, '}'].join(
        '\n',
      ),
    );
    return name;
  }

  private arrayType(s: Schema, hint: string): string {
    if (s.prefixItems) {
      const parts = s.prefixItems.map((item, i) => this.typeOf(item, hint + 'Item' + i));
      return '(' + parts.join(', ') + ')';
    }
    return 'Vec<' + (s.items ? this.typeOf(s.items, hint + 'Item') : 'serde_json::Value') + '>';
  }

  private objectType(s: Schema, hint: string): string {
    if (s.properties) return this.struct(s, hint, null);
    if (typeof s.additionalProperties === 'object') {
      const value = this.typeOf(s.additionalProperties, hint + 'Value');
      return 'std::collections::BTreeMap<String, ' + value + '>';
    }
    if (s.additionalProperties === false) fail('closed object without properties at ' + hint);
    return 'serde_json::Map<String, serde_json::Value>';
  }

  /** Emits a struct; `skip` names the discriminator field a tagged enum owns. */
  struct(s: Schema, hint: string, skip: string | null): string {
    const cached = this.byObject.get(s);
    if (cached) return cached;
    if (this.inProgress.has(s)) fail('recursive schema at ' + hint + ' needs Box support');
    this.inProgress.add(s);
    const name = this.nameFor(s, hint);
    const fields: string[] = [];
    const checks: string[] = [];
    for (const [prop, ps] of Object.entries(s.properties ?? {})) {
      if (prop === skip) continue;
      const field = this.field(name, prop, ps, s.required?.includes(prop) ?? false);
      fields.push(field.decl);
      checks.push(...field.checks);
    }
    const deny = s.additionalProperties === false ? ['#[serde(deny_unknown_fields)]'] : [];
    const head = [...docLines(s.description), DERIVES, ...deny, 'pub struct ' + name + ' {'];
    this.defs.push([...head, ...fields, '}', this.validateImpl(name, checks)].join('\n'));
    this.inProgress.delete(s);
    this.byObject.set(s, name);
    return name;
  }

  private field(owner: string, prop: string, s: Schema, required: boolean) {
    const { inner, nullable } = splitNull(s);
    const ty = this.innerType(inner, owner + pascal(prop));
    const ident = fieldIdent(prop);
    const attrs: string[] = [];
    if (ident.replace(/^r#/, '') !== prop) attrs.push('rename = ' + rustString(prop));
    let full = ty;
    let pattern = '';
    if (required && nullable) {
      // A deserialize_with keeps serde from treating a missing required field as null.
      attrs.push('deserialize_with = "Option::deserialize"');
      full = 'Option<' + ty + '>';
      pattern = 'Some(v)';
    } else if (!required && !nullable) {
      attrs.push('default', 'skip_serializing_if = "Option::is_none"');
      full = 'Option<' + ty + '>';
      pattern = 'Some(v)';
    } else if (!required) {
      attrs.push('default', 'skip_serializing_if = "Option::is_none"');
      attrs.push('with = "::serde_with::rust::double_option"');
      full = 'Option<Option<' + ty + '>>';
      pattern = 'Some(Some(v))';
    }
    const decl = [
      ...docLines(s.description),
      ...(attrs.length ? ['#[serde(' + attrs.join(', ') + ')]'] : []),
      'pub ' + ident + ': ' + full + ',',
    ].join('\n');
    const body = this.checks(inner, ty, owner + '.' + prop);
    if (body.length === 0) return { decl, checks: [] };
    const target = '&self.' + ident;
    if (!pattern) return { decl, checks: ['{', 'let v = ' + target + ';', ...body, '}'] };
    return { decl, checks: ['if let ' + pattern + ' = ' + target + ' {', ...body, '}'] };
  }

  private validateImpl(name: string, checks: string[]): string {
    if (checks.length > 0) this.checked.add(name);
    return [
      'impl ' + name + ' {',
      '/// Checks the schema limits (maxLength, maxItems, maximum) of this value.',
      'pub fn validate(&self) -> Result<(), crate::LimitError> {',
      ...checks,
      'Ok(())',
      '}',
      '}',
    ].join('\n');
  }

  /**
   * Statements that check `v: &T` against the limits of the non-null schema `s`,
   * where `ty` is the Rust type of `s` and `p` the schema path for errors.
   */
  private checks(s: Schema, ty: string, p: string, asInt = false): string[] {
    const P = rustString(p);
    if (hasConst(s)) return [];
    if (s.enum) {
      if (isStringEnum(s)) return [];
      return ['crate::limits::check_int_enum(' + P + ', *v, &' + JSON.stringify(s.enum) + ')?;'];
    }
    if (s.oneOf ?? s.anyOf) return this.checked.has(ty) ? ['v.validate()?;'] : [];
    switch (s.type) {
      case 'string':
        if (s.maxLength === undefined) return [];
        return ['crate::limits::check_max_length(' + P + ', v, ' + s.maxLength + ')?;'];
      case 'integer':
        if (s.maximum === undefined) return [];
        return ['crate::limits::check_max_int(' + P + ', *v, ' + s.maximum + ')?;'];
      case 'number':
        return this.numberChecks(s, P, asInt);
      case 'array':
        return this.arrayChecks(s, ty, p);
      case 'object':
        return this.objectChecks(s, ty, p);
      default:
        return [];
    }
  }

  private numberChecks(s: Schema, P: string, asInt: boolean): string[] {
    if (s.maximum === undefined) return [];
    if (asInt && Number.isInteger(s.maximum)) {
      return ['crate::limits::check_max_int(' + P + ', *v, ' + s.maximum + ')?;'];
    }
    const value = asInt ? '*v as f64' : '*v';
    return [
      'crate::limits::check_max_num(' + P + ', ' + value + ', ' + floatLiteral(s.maximum) + ')?;',
    ];
  }

  private arrayChecks(s: Schema, ty: string, p: string): string[] {
    if (s.prefixItems) {
      const parts = splitTypeList(ty.slice(1, -1));
      return s.prefixItems.flatMap((item, i) => {
        const body = this.nullableChecks(item, parts[i], p + '[' + i + ']');
        return body.length ? ['{', 'let v = &v.' + i + ';', ...body, '}'] : [];
      });
    }
    const out: string[] = [];
    if (s.maxItems !== undefined) {
      out.push(
        'crate::limits::check_max_items(' + rustString(p) + ', v.len(), ' + s.maxItems + ')?;',
      );
    }
    if (!s.items) return out;
    const body = this.nullableChecks(s.items, ty.slice('Vec<'.length, -1), p + '[]');
    return body.length ? [...out, 'for v in v {', ...body, '}'] : out;
  }

  private objectChecks(s: Schema, ty: string, p: string): string[] {
    if (s.properties) return this.checked.has(ty) ? ['v.validate()?;'] : [];
    if (typeof s.additionalProperties !== 'object') return [];
    const valueTy = ty.slice('std::collections::BTreeMap<String, '.length, -1);
    const body = this.nullableChecks(s.additionalProperties, valueTy, p + '{}');
    return body.length ? ['for v in v.values() {', ...body, '}'] : [];
  }

  /** Checks for an element that may be nullable (its Rust type is then Option<T>). */
  private nullableChecks(s: Schema, ty: string, p: string): string[] {
    const { inner, nullable } = splitNull(s);
    if (!nullable) return this.checks(inner, ty, p);
    const body = this.checks(inner, ty.slice('Option<'.length, -1), p);
    return body.length ? ['if let Some(v) = v {', ...body, '}'] : [];
  }

  private unionType(s: Schema, alts: Schema[], hint: string): string {
    const cached = this.byObject.get(s);
    if (cached) return cached;
    if (alts.every(isStringEnum)) {
      return this.stringEnum(s, [...new Set(alts.flatMap(enumValues))], hint);
    }
    const name = this.nameFor(s, hint);
    this.byObject.set(s, name);
    const variants = this.unionVariants(alts, name);
    const body = variants.map((v) => v.ident + '(' + v.ty + '),');
    const head = [
      ...docLines(s.description),
      DERIVES,
      '#[serde(untagged)]',
      'pub enum ' + name + ' {',
    ];
    this.defs.push([...head, ...body, '}', this.unionValidate(name, variants)].join('\n'));
    return name;
  }

  /**
   * Groups branches by Rust type. Serde tries untagged variants in order, so closed
   * types (structs, enums) go first, integers before numbers, free strings last.
   */
  private unionVariants(alts: Schema[], name: string): UnionVariant[] {
    const byType = new Map<string, UnionVariant>();
    alts.forEach((alt, i) => {
      const ty = this.typeOf(alt, name + 'Variant' + i);
      const existing = byType.get(ty);
      if (existing) existing.branches.push(alt);
      else byType.set(ty, { ident: unionIdent(ty, i), ty, branches: [alt] });
    });
    const ints = byType.get('i64');
    const nums = byType.get('f64');
    // An integer JSON value lands in the i64 variant but is also valid for a number branch.
    if (ints && nums) ints.branches.push(...nums.branches);
    const rank = (ty: string) => ({ i64: 1, f64: 2, bool: 1, String: 3 })[ty] ?? 0;
    return [...byType.values()].sort((a, b) => rank(a.ty) - rank(b.ty));
  }

  private unionArm(name: string, variant: UnionVariant): string | null {
    const asInt = variant.ty === 'i64';
    const per = variant.branches.map((b) =>
      this.checks(splitNull(b).inner, variant.ty, name, asInt),
    );
    // A branch without limits accepts every value of this variant.
    if (per.some((c) => c.length === 0)) return null;
    const blocks = per.map((c) =>
      c.length === 1 && c[0].endsWith('?;')
        ? c[0].slice(0, -2)
        : '(|| -> Result<(), crate::LimitError> {\n' + c.join('\n') + '\nOk(())\n})()',
    );
    const expr =
      blocks.length === 1 ? blocks[0] : 'crate::limits::any_of([\n' + blocks.join(',\n') + '\n])';
    return 'Self::' + variant.ident + '(v) => ' + expr + ',';
  }

  private unionValidate(name: string, variants: UnionVariant[]): string {
    const arms = variants.map((v) => this.unionArm(name, v)).filter((a): a is string => a !== null);
    if (arms.length > 0) this.checked.add(name);
    const body = arms.length
      ? ['match self {', ...arms, '_ => Ok(()),', '}']
      : ['let _ = self;', 'Ok(())'];
    return [
      'impl ' + name + ' {',
      '/// Checks the schema limits; an `anyOf` value passes when any matching branch passes.',
      'pub fn validate(&self) -> Result<(), crate::LimitError> {',
      ...body,
      '}',
      '}',
    ].join('\n');
  }
}

function unionIdent(ty: string, index: number): string {
  const primitive: Record<string, string> = {
    String: 'Text',
    i64: 'Integer',
    f64: 'Number',
    bool: 'Boolean',
  };
  if (primitive[ty]) return primitive[ty];
  if (/^[A-Z][A-Za-z0-9]*$/.test(ty)) return ty;
  return 'Variant' + index;
}

/** Splits "A, B<C, D>, E" at top-level commas. */
function splitTypeList(list: string): string[] {
  const parts: string[] = [];
  let depth = 0;
  let start = 0;
  for (let i = 0; i < list.length; i++) {
    const c = list[i];
    if (c === '<' || c === '(') depth++;
    else if (c === '>' || c === ')') depth--;
    else if (c === ',' && depth === 0) {
      parts.push(list.slice(start, i).trim());
      start = i + 1;
    }
  }
  parts.push(list.slice(start).trim());
  return parts;
}

// ── Tagged message enums ────────────────────────────────────────────────────

function tagOf(variant: Schema): string {
  const tag = variant.properties?.type;
  if (!tag || typeof tag.const !== 'string')
    fail('variant without a const type: ' + schemaName(variant));
  if (!variant.required?.includes('type'))
    fail('variant with optional type: ' + schemaName(variant));
  return tag.const as string;
}

function messageEnum(model: RustModel, name: string, union: Schema): string {
  const variants = (union.oneOf ?? []).map((variant) => {
    const struct = schemaName(variant) ?? fail('anonymous variant in ' + name);
    return { tag: tagOf(variant), ident: struct, struct: model.struct(variant, struct, 'type') };
  });
  const tags = variants.map((v) => v.tag);
  if (new Set(tags).size !== tags.length) fail('duplicate type tags in ' + name);
  const body = variants.map(
    (v) => '#[serde(rename = ' + rustString(v.tag) + ')]\n' + v.ident + '(' + v.struct + '),',
  );
  const arms = variants.map((v) => 'Self::' + v.ident + '(m) => m.validate(),');
  return [
    '/// Every `' + name + '` variant, tagged by its `type` field.',
    DERIVES,
    '#[serde(tag = "type")]',
    'pub enum ' + name + ' {',
    ...body,
    '}',
    'impl ' + name + ' {',
    '/// Checks the schema limits (maxLength, maxItems, maximum) of the message.',
    'pub fn validate(&self) -> Result<(), crate::LimitError> {',
    'match self {',
    ...arms,
    '}',
    '}',
    '}',
  ].join('\n');
}

// ── Samples for the round-trip tests ───────────────────────────────────────

const FORMAT_SAMPLES: Record<string, string> = {
  uuid: '00000000-0000-4000-8000-000000000000',
  'date-time': '2026-01-01T00:00:00Z',
  date: '2026-01-01',
  uri: 'https://example.com',
};
const STRING_CANDIDATES = ['a', '2026-01-01', '000000000000', '00000000'];

function stringFits(s: Schema, value: string): boolean {
  const length = [...value].length;
  if (s.minLength !== undefined && length < s.minLength) return false;
  if (s.maxLength !== undefined && length > s.maxLength) return false;
  return s.pattern === undefined || new RegExp(s.pattern, 'u').test(value);
}

function sampleString(s: Schema): string {
  const formatted = s.format ? FORMAT_SAMPLES[s.format] : undefined;
  const candidates = formatted ? [formatted] : [...STRING_CANDIDATES, 'a'.repeat(s.minLength ?? 1)];
  return (
    candidates.find((c) => stringFits(s, c)) ?? fail('no sample string for ' + JSON.stringify(s))
  );
}

function sampleNumber(s: Schema, integer: boolean): number {
  const min = s.minimum ?? 0;
  // A fractional sample keeps f64 round trips exact (1 would come back as 1.0).
  const value = integer ? min : min + 0.5;
  if (s.maximum === undefined || value <= s.maximum) return value;
  if (min <= s.maximum) return min;
  return fail('no sample number for ' + JSON.stringify(s));
}

/** Builds minimal samples (nulls false) or samples that null every reachable nullable field. */
class Sampler {
  private readonly memo = new Map<Schema, boolean>();

  constructor(private readonly nulls: boolean) {}

  /** Whether a nullable field is reachable inside `s` (including `s` itself). */
  reachesNull(s: Schema): boolean {
    const known = this.memo.get(s);
    if (known !== undefined) return known;
    this.memo.set(s, false);
    const children = [
      ...Object.values(s.properties ?? {}),
      ...(s.items ? [s.items] : []),
      ...(s.prefixItems ?? []),
      ...(s.oneOf ?? []),
      ...(s.anyOf ?? []),
      ...(typeof s.additionalProperties === 'object' ? [s.additionalProperties] : []),
    ];
    const result = splitNull(s).nullable || children.some((c) => this.reachesNull(c));
    this.memo.set(s, result);
    return result;
  }

  sample(s: Schema): unknown {
    const { inner, nullable } = splitNull(s);
    if (nullable && this.nulls) return null;
    if (hasConst(inner)) return inner.const;
    if (inner.enum) return inner.enum[0];
    const alts = inner.oneOf ?? inner.anyOf;
    if (alts) return this.sample((this.nulls && alts.find((a) => this.reachesNull(a))) || alts[0]);
    return this.sampleTyped(inner);
  }

  private sampleTyped(s: Schema): unknown {
    switch (s.type) {
      case 'string':
        return sampleString(s);
      case 'integer':
        return sampleNumber(s, true);
      case 'number':
        return sampleNumber(s, false);
      case 'boolean':
        return false;
      case 'array':
        return this.sampleArray(s);
      case 'object':
        return this.sampleObject(s);
      default:
        return {};
    }
  }

  private sampleArray(s: Schema): unknown[] {
    if (s.prefixItems) return s.prefixItems.map((item) => this.sample(item));
    const items = s.items;
    if (!items) return [];
    const wanted = this.nulls && this.reachesNull(items) ? 1 : 0;
    const count = Math.max(s.minItems ?? 0, wanted);
    return Array.from({ length: count }, () => this.sample(items));
  }

  private sampleObject(s: Schema): Record<string, unknown> {
    const out: Record<string, unknown> = {};
    if (s.properties) {
      for (const [prop, ps] of Object.entries(s.properties)) {
        const include = s.required?.includes(prop) || (this.nulls && this.reachesNull(ps));
        if (include) out[prop] = this.sample(ps);
      }
      return out;
    }
    const value = s.additionalProperties;
    if (typeof value === 'object' && this.nulls && this.reachesNull(value))
      out.key = this.sample(value);
    return out;
  }
}

function rawString(json: string): string {
  if (json.includes('"#')) fail('sample needs a longer raw string delimiter: ' + json);
  return 'r#"' + json + '"#';
}

function samplesConst(name: string, doc: string, samples: unknown[]): string {
  const items = samples.map((sample) => rawString(JSON.stringify(sample)) + ',');
  return ['/// ' + doc, 'pub const ' + name + ': &[&str] = &[', ...items, '];'].join('\n');
}

function samplesModule(server: Schema, client: Schema): string {
  const minimal = new Sampler(false);
  const nulls = new Sampler(true);
  const variants = (union: Schema) => union.oneOf ?? [];
  const withNull = (union: Schema) => variants(union).filter((v) => nulls.reachesNull(v));
  const nullDoc = (name: string) =>
    '`' + name + '` samples with every reachable nullable field set to `null`.';
  return [
    BANNER,
    '//! Schema-generated samples: one minimal valid message per variant, and one message',
    '//! per variant with a nullable field where every reachable nullable field is `null`.',
    '',
    samplesConst(
      'SERVER_MINIMAL',
      'One minimal valid sample per `ServerMessage` variant.',
      variants(server).map((v) => minimal.sample(v)),
    ),
    samplesConst(
      'CLIENT_MINIMAL',
      'One minimal valid sample per `ClientMessage` variant.',
      variants(client).map((v) => minimal.sample(v)),
    ),
    samplesConst(
      'SERVER_NULLS',
      nullDoc('ServerMessage'),
      withNull(server).map((v) => nulls.sample(v)),
    ),
    samplesConst(
      'CLIENT_NULLS',
      nullDoc('ClientMessage'),
      withNull(client).map((v) => nulls.sample(v)),
    ),
    '',
  ].join('\n');
}

// ── Main ────────────────────────────────────────────────────────────────────

function messagesModule(schemas: Record<string, Schema>): string {
  const model = new RustModel(Object.keys(schemas));
  const server = messageEnum(model, 'ServerMessage', schemas.ServerMessage);
  const client = messageEnum(model, 'ClientMessage', schemas.ClientMessage);
  return [
    BANNER,
    '//! Board protocol messages (`ServerMessage`, `ClientMessage`) and the types they use.',
    '',
    '// Generated code: shapes and names come from the schema, so style lints do not apply;',
    '// correctness is covered by the round-trip tests in tests/roundtrip.rs.',
    '#![allow(missing_docs, clippy::all, clippy::pedantic)]',
    '',
    'use serde::{Deserialize, Serialize};',
    '',
    server,
    '',
    client,
    '',
    ...model.defs.flatMap((def) => [def, '']),
  ].join('\n');
}

async function main(): Promise<void> {
  const { document, diagnostics } = await new Parser().parse(fs.readFileSync(YAML_PATH, 'utf-8'));
  if (!document) {
    fail('parser produced no document: ' + diagnostics.map((d) => d.message).join('; '));
  }
  const json = document.json() as { components?: { schemas?: Record<string, Schema> } };
  const schemas = json.components?.schemas;
  if (!schemas?.ServerMessage || !schemas.ClientMessage)
    fail('ServerMessage/ClientMessage schemas missing');

  fs.writeFileSync(MESSAGES_PATH, messagesModule(schemas), 'utf-8');
  fs.mkdirSync(path.dirname(SAMPLES_PATH), { recursive: true });
  fs.writeFileSync(
    SAMPLES_PATH,
    samplesModule(schemas.ServerMessage, schemas.ClientMessage),
    'utf-8',
  );
  // rustfmt runs inside rust/ so rust-toolchain.toml selects the pinned toolchain.
  execFileSync('rustfmt', ['--edition', '2024', MESSAGES_PATH, SAMPLES_PATH], {
    cwd: RUST_DIR,
    stdio: 'inherit',
  });
  const rel = (p: string) => path.relative(REPO_ROOT, p);
  console.log('[generate-rust-messages] wrote ' + rel(MESSAGES_PATH) + ' and ' + rel(SAMPLES_PATH));
}

main().catch((err: unknown) => {
  console.error(err);
  process.exit(1);
});
