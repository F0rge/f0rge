import type { components, paths } from "./generated/api-schema";
import { localIsoDate } from "./dates";
import { staffFetch } from "./staff-fetch";
import { downloadApiFile } from "./download";
import {
  normalizePick,
  normalizePickList,
  normalizePickSettings,
  normalizePreview,
  type CreatePickPayload,
  type UpdatePickPayload,
} from "./picks";

/** Server shapes, generated from the backend's OpenAPI document (`npm run codegen:api`). */
type Schema = components["schemas"];
/** A server `str` field whose values the UI relies on; the backend types it as plain str. */
type WithLiteral<T, K extends keyof T, V extends T[K]> = Omit<T, K> & { [P in K]: V };

export type AuthUser = Schema["MeResponse"];

export type User = Schema["UserResponse"];

export type Role = Schema["RoleResponse"];

export type UpdateUserPayload = Schema["UserUpdate"];

export type UpdateProfilePayload = Schema["ProfileUpdate"];

export class ApiError extends Error {
  readonly status: number;
  readonly detail: unknown;

  constructor(status: number, message: string, detail?: unknown) {
    super(message);
    this.name = "ApiError";
    this.status = status;
    this.detail = detail;
  }
}

/** The `code` of a 409 the server explained with `{ code, message, ... }`; null for any other failure. */
export function conflictCode(error: unknown): string | null {
  if (!(error instanceof ApiError) || error.status !== 409) return null;
  const detail = error.detail;
  return detail && typeof detail === "object" && "code" in detail && typeof detail.code === "string"
    ? detail.code
    : null;
}

export type Page<T> = { items: T[]; total: number };
export const PAGE_SIZES = [10, 25, 50] as const;
export type ListParams = {
  limit?: number;
  offset?: number;
  q?: string;
  status?: string;
  invoice_id?: string;
  bill_id?: string;
  needs_skus?: boolean;
};

function listQuery({ limit, offset, q, status, invoice_id, bill_id, needs_skus }: ListParams = {}) {
  return {
    limit: limit ?? 50,
    offset: offset ?? 0,
    q: q?.trim(),
    status: status?.trim(),
    invoice_id,
    bill_id,
    needs_skus: needs_skus || undefined,
  };
}

const TIMEOUT_STATUSES = new Set([408, 499, 504]);

export function callName(method: string, path: string): string {
  const route = (path.split("?")[0] || path).replace(/^\/api\/v1/, "") || path;
  return `${method.toUpperCase()} ${route}`;
}

function isTimeoutStatus(status: number): boolean {
  return TIMEOUT_STATUSES.has(status);
}

function isTimeoutError(error: unknown): boolean {
  if (!error || typeof error !== "object") {
    return false;
  }
  const name = "name" in error ? String(error.name) : "";
  const message = "message" in error ? String(error.message) : "";
  return name === "AbortError" || name === "TimeoutError" || /timed?\s*out/i.test(message);
}

export function formatTransportError(call: string, error: unknown): string {
  if (isTimeoutError(error)) {
    return `${call} timed out`;
  }
  return `${call} failed`;
}

export function formatHttpError(
  call: string,
  status: number,
  statusText: string,
  detail: string,
): string {
  if (
    isTimeoutStatus(status) ||
    /timed?\s*out/i.test(detail) ||
    /timed?\s*out/i.test(statusText)
  ) {
    return `${call} timed out`;
  }
  const trimmed = detail.trim();
  const generic =
    !trimmed ||
    trimmed === "Request failed" ||
    trimmed === statusText ||
    trimmed.toLowerCase() === "internal server error";
  if (generic) {
    return status ? `${call} failed (${status})` : `${call} failed`;
  }
  return trimmed;
}

function detailMessage(detail: unknown, fallback: string): string {
  if (typeof detail === "string") {
    return detail;
  }
  if (Array.isArray(detail)) {
    const first = detail[0] as { msg?: unknown } | undefined;
    if (first && typeof first.msg === "string") {
      return first.msg;
    }
  }
  if (detail && typeof detail === "object" && "code" in detail) {
    const coded = detail as { code?: unknown; message?: unknown };
    const code = coded.code;
    if (code === "document_llm_unconfigured") {
      return "Document reading is not configured. Add the OpenRouter key on the API.";
    }
    if (typeof coded.message === "string" && coded.message.trim()) {
      return coded.message;
    }
    if (typeof code === "string") {
      return code;
    }
  }
  return fallback;
}

function payloadDetail(body: unknown): unknown {
  if (body && typeof body === "object" && !Array.isArray(body) && "detail" in body) {
    return (body as { detail: unknown }).detail;
  }
  return undefined;
}

async function readErrorPayload(
  response: Response,
): Promise<{ message: string; detail: unknown }> {
  const fallback = response.statusText || "Request failed";
  try {
    const body: unknown = await response.json();
    const detail = payloadDetail(body);
    return { message: detailMessage(detail, fallback), detail };
  } catch {
    return { message: fallback, detail: undefined };
  }
}

export async function parseErrorMessage(response: Response): Promise<string> {
  const payload = await readErrorPayload(response);
  return payload.message;
}

export async function apiFetch<T>(path: string, options: RequestInit = {}): Promise<T> {
  const headers = new Headers(options.headers);
  // The browser sets an upload's own content type, with its boundary.
  if (options.body && !(options.body instanceof FormData) && !headers.has("Content-Type")) {
    headers.set("Content-Type", "application/json");
  }
  const call = callName(options.method ?? "GET", path);

  let response: Response;
  try {
    response = await staffFetch(`/api/v1${path}`, {
      ...options,
      credentials: "include",
      headers,
    });
  } catch (error) {
    throw new ApiError(0, formatTransportError(call, error));
  }

  if (!response.ok) {
    const payload = await readErrorPayload(response);
    throw new ApiError(
      response.status,
      formatHttpError(call, response.status, response.statusText, payload.message),
      payload.detail,
    );
  }

  if (response.status === 204) {
    return undefined as T;
  }

  return response.json() as Promise<T>;
}

type Method = "get" | "post" | "put" | "patch" | "delete";
/** Every `METHOD /path` in the OpenAPI document, without the `/api/v1` prefix. */
type Route = {
  [P in keyof paths]: {
    [M in Method]: paths[P][M] extends { responses: unknown }
      ? P extends `/api/v1${infer Path}` ? `${Uppercase<M>} ${Path}` : never
      : never;
  }[Method];
}[keyof paths];
type Operation<R extends Route> = R extends `${infer M} ${infer Path}`
  ? paths[`/api/v1${Path}` & keyof paths][Lowercase<M> & Method]
  : never;
type JsonType = "application/json";
type FormType = "multipart/form-data";
type BodylessRoute = { [R in Route]: Operation<R> extends { requestBody: unknown } ? never : R }[Route];
type RouteTaking<Media extends string> = {
  [R in Route]: Operation<R> extends { requestBody?: infer B }
    ? [NonNullable<B>] extends [never] ? never : NonNullable<B> extends { content: Record<Media, unknown> } ? R : never
    : never;
}[Route];
type Payload<R extends Route> = Operation<R> extends { requestBody?: infer B }
  ? NonNullable<B> extends { content: { "application/json": infer T } } ? T : never
  : never;
/** The backend types a purchase order's status as plain str; the UI relies on the known values. */
type Narrow<T> = T extends Schema["PurchaseOrderResponse"] ? PurchaseOrder : T;
type Result<R extends Route> = Operation<R> extends { responses: infer S }
  ? { [K in keyof S]: K extends 200 | 201
      ? S[K] extends { content: { "application/json": infer T } } ? Narrow<T> : never
      : K extends 204 ? void : never }[keyof S]
  : never;
type Query<R extends Route> = Operation<R> extends { parameters: { query?: infer Q } } ? Partial<Q> : never;
/** One string per `{placeholder}` in the path. */
type Ids<Path extends string> = Path extends `${string}{${string}}${infer Rest}` ? [id: string, ...Ids<Rest>] : [];
type CallInit<R extends Route> = { query?: Query<R>; signal?: AbortSignal };

/** Undefined, null and blank values are left out; an array repeats its key. */
function queryString(query: object = {}): string {
  const search = new URLSearchParams();
  for (const [key, value] of Object.entries(query)) {
    for (const item of Array.isArray(value) ? value : [value]) {
      if (item !== undefined && item !== null && item !== "") search.append(key, String(item));
    }
  }
  return search.size ? `?${search}` : "";
}

function fillRoute(route: string, args: unknown[]): { method: string; path: string; body: unknown } {
  const [method, template] = route.split(" ");
  let next = 0;
  const path = template.replace(/\{\w+\}/g, () => String(args[next++]));
  return { method, path, body: args[next] };
}

/**
 * A request without a body, as a function of the path's ids. Arguments past the ids are
 * ignored, because React Query and event handlers pass their own when given the function itself.
 */
function call<R extends BodylessRoute>(route: R, { query, signal }: CallInit<R> = {}) {
  return (...ids: Ids<R>): Promise<Result<R>> => {
    const { method, path } = fillRoute(route, ids);
    return apiFetch(path + queryString(query), { method, signal });
  };
}

/** A request with a JSON body, as a function of the path's ids and then the payload. */
function send<R extends RouteTaking<JsonType>>(route: R, { query, signal }: CallInit<R> = {}) {
  return (...args: [...Ids<R>, payload: Payload<R>]): Promise<Result<R>> => {
    const { method, path, body } = fillRoute(route, args);
    return apiFetch(path + queryString(query), { method, body: JSON.stringify(body), signal });
  };
}

/** A multipart upload, as a function of the path's ids and then the form. */
function upload<R extends RouteTaking<FormType>>(route: R) {
  return (...args: [...Ids<R>, form: FormData]): Promise<Result<R>> => {
    const { method, path, body } = fillRoute(route, args);
    return apiFetch(path, { method, body: body as FormData });
  };
}

/** Fields left undefined are not sent. */
function formOf(fields: Record<string, string | Blob | undefined>): FormData {
  const form = new FormData();
  for (const [name, value] of Object.entries(fields)) {
    if (value !== undefined) form.append(name, value);
  }
  return form;
}

/** Saves a document's PDF under its own number, or opens it in a new tab. */
function downloadPdf(route: Extract<BodylessRoute, `GET ${string}}/pdf` | `GET ${string}}/file`>, mode?: "open") {
  return (id: string, documentNumber: string): Promise<void> =>
    downloadApiFile(`/api/v1${fillRoute(route, [id]).path}`, `${documentNumber}.pdf`, mode);
}

export const logout = call("POST /auth/logout");
export const getMe = call("GET /auth/me");
export const updateUser = send("PATCH /users/{user_id}");
export const listRoles = call("GET /roles");
export const createRole = send("POST /roles");
export const updateRole = send("PATCH /roles/{role_id}");

export const updateProfile = (payload: UpdateProfilePayload) =>
  apiFetch<AuthUser>("/profile", { method: "PATCH", body: JSON.stringify(payload) });

export {
  formatFxGainLoss,
  formatPriceAmount,
  formatZarAmount,
  parsePriceInput,
  roundHalfUp,
  vatPercentLabel,
} from "./money";

export {
  can,
  canManageCustomerCredit,
  canManageLocations,
  canMutateBooks,
  canMutateCatalogue,
  canMutateCustomers,
  canMutateDeliveries,
  canMutateLaybys,
  canMutateOrders,
  canMutatePicks,
  canMutateQuotes,
  canMutateReturns,
  canMutateSettings,
  canRaisePo,
  canReceive,
  canReceiveTransfer,
  canTransfer,
  canUseTill,
  canViewCostAudit,
} from "./permissions";

export type {
  CreatePickPayload,
  PickDefaultAllocations,
  PickDocument,
  PickPreview,
  UpdatePickPayload,
} from "./picks";

export type LocationType = Schema["LocationType"];

export type Location = Schema["LocationResponse"];

export type CreateLocationPayload = Schema["LocationCreate"];

export const listLocations = call("GET /locations");
export const createLocation = send("POST /locations");
export const updateLocation = send("PATCH /locations/{location_id}");

export const LOCATION_TYPES: { value: LocationType; label: string }[] = [
  { value: "warehouse", label: "Warehouse" },
  { value: "showroom", label: "Showroom" },
];

export function isActiveLocation(loc: Location): boolean {
  return !loc.is_archived;
}

export type LocationBin = Schema["LocationBinResponse"];

export const listLocationBins = call("GET /locations/{location_id}/bins");
export const createLocationBin = send("POST /locations/{location_id}/bins");
export const generateLocationBinGrid = send("POST /locations/{location_id}/bins/grid");
export const updateLocationBin = send("PATCH /locations/{location_id}/bins/{bin_id}");

export type SupplierOption = Schema["SupplierOption"];

export type Supplier = Schema["SupplierResponse"];

export type CreateSupplierPayload = Schema["SupplierCreate"];

export type ArchiveCounts = Schema["PartyArchiveCounts"];

export const listSupplierOptions = (archived: boolean | "all" = false) =>
  call("GET /suppliers/options", { query: { archived: `${archived}` } })();

export const setSupplierArchived = (id: string, isArchived: boolean) =>
  send("PATCH /suppliers/{supplier_id}/archive")(id, { is_archived: isArchived });

export const createSupplier = send("POST /suppliers");

export type PriceListOption = Schema["PriceListOption"];

export type WorkspacePriceListRow = Schema["WorkspacePriceListRow"];

export type PriceList = Schema["PriceListResponse"];

export type CreatePriceListPayload = Schema["PriceListCreate"];

export type UpdatePriceListPayload = Schema["PriceListUpdate"];

export const getPriceList = call("GET /price-lists/{price_list_id}");
export const listPriceListOptions = call("GET /price-lists/options");

export const createPriceList = (payload: CreatePriceListPayload) =>
  send("POST /price-lists")({ ...payload, name: payload.name.trim() });

export const updatePriceList = (id: string, payload: UpdatePriceListPayload) =>
  send("PATCH /price-lists/{price_list_id}")(id, { ...payload, name: payload.name.trim() });

export const upsertPriceListItem = send("PUT /price-lists/{price_list_id}/items");
export const deletePriceListItem = call("DELETE /price-lists/{price_list_id}/items/{sku_id}");

export type Proforma = Schema["ProformaResponse"];

export type CreateProformaPayload = {
  supplier_id: string;
  invoice_number: string;
  invoice_date: string;
  currency?: string;
  file: File;
};

export const listProformaOptions = (supplierId: string) =>
  call("GET /proformas/options", { query: { supplier_id: supplierId } })();

export const createProforma = ({ supplier_id, invoice_number, invoice_date, currency, file }: CreateProformaPayload) =>
  upload("POST /proformas")(
    formOf({ supplier_id, invoice_number, invoice_date, currency: currency || undefined, file }),
  );

export const downloadProformaPdf = downloadPdf("GET /proformas/{proforma_id}/file");

export type IntakeCharge = Schema["ChargeOut"];

export type ProformaReview = Schema["ProformaReview"];

type ProformaConfirmLine = {
  supplier_code?: string | null;
  description: string;
  qty: number;
  unit_price: string;
  discount_percent?: string | null;
  vat_rate?: string | null;
  sku_id?: string | null;
  skip: boolean;
};

export type ProformaConfirmPayload = {
  supplier_id?: string | null;
  create_supplier?: {
    name: string;
    vat_number?: string | null;
    address?: string | null;
    default_currency?: string | null;
  } | null;
  document_number: string;
  document_date: string;
  currency: string;
  payment_terms?: string | null;
  deposit?: string | null;
  vat_total?: string | null;
  total?: string | null;
  charges: { description: string; amount: string }[];
  lines: ProformaConfirmLine[];
  submit_for_approval?: boolean;
};

export const extractProforma = (file: File) => upload("POST /document-intake/proformas/extract")(formOf({ file }));

export const confirmProforma = (file: File, payload: ProformaConfirmPayload) =>
  upload("POST /document-intake/proformas/confirm")(formOf({ file, payload: JSON.stringify(payload) }));

export const suggestIntakeSku = send("POST /document-intake/sku-suggestions");
export const createIntakeSku = send("POST /document-intake/skus");

export type SkuLabel = Schema["SkuLabel"];
export type SkuOption = Schema["SkuOption"];

export type Sku = Schema["SkuResponse"];
/** Restored document lines may carry an archived SKU fetched by ID. */
export type SaleSku = SkuOption | Sku;
export type SaleCustomer = CustomerOption | CustomerCrm;

export type WorkspaceSkuRow = Schema["WorkspaceSkuRow"];

export type SkuProductDetails = Partial<
  Pick<Sku, "width_cm" | "depth_cm" | "height_cm" | "diameter_cm" | "piece_count" | "notes" | "swatch_hex">
>;

export type UpdateSkuPricePayload = Schema["SkuUpdate"];

export type SkuPricePreviewRequest = Schema["SkuPricePreviewRequest"];
export type SkuPricePreviewResponse = Schema["SkuPricePreviewResponse"];

export type CreateSkuPayload = Schema["SkuCreate"];

export type SkuListParams = {
  lifecycle?: "active" | "archived" | "all";
  limit?: number;
  offset?: number;
  q?: string;
  category?: string;
  preferred_supplier_id?: string;
};

export type SkuListPage = Schema["SkuListPage"];

function skuListQuery({ lifecycle, limit, offset, q, category, preferred_supplier_id }: SkuListParams = {}) {
  return {
    lifecycle,
    limit,
    offset: offset || undefined,
    q: q?.trim(),
    category: category?.trim(),
    preferred_supplier_id,
  };
}

export const listSkuLabels = (options?: Pick<SkuListParams, "q" | "limit">) =>
  call("GET /skus/labels", { query: skuListQuery(options) })();

export const listSkuOptions = (lifecycle: "active" | "all" = "active") =>
  call("GET /skus/options", { query: { lifecycle } })();

export async function getSkuByBarcode(barcode: string): Promise<SkuOption | null> {
  const options = await apiFetch<SkuOption[]>(`/skus/options?lifecycle=all&our_barcode=${encodeURIComponent(barcode)}`);
  return options[0] ?? null;
}

export const listSkus = (options?: Pick<SkuListParams, "category" | "q" | "preferred_supplier_id" | "lifecycle">) =>
  apiFetch<Sku[]>(`/skus${queryString(skuListQuery(options))}`);

export const listSkusPage = (options: SkuListParams & { limit: number }) =>
  apiFetch<SkuListPage>(`/skus${queryString(skuListQuery(options))}`);

export const listSkuUnitCosts = (options?: SkuListParams) =>
  call("GET /skus/unit-costs", { query: skuListQuery(options) })();

export const getSku = call("GET /skus/{sku_id}");

export const createSku = (payload: CreateSkuPayload) =>
  send("POST /skus")({
    ...payload,
    our_barcode: payload.our_barcode?.trim() || undefined,
    category: payload.category?.trim() || undefined,
    opening_date: payload.opening_date?.trim() || undefined,
    carton_count: (payload.carton_count ?? 0) < 1 ? undefined : payload.carton_count,
  });

export const uploadSkuPhoto = (id: string, photo: File) => upload("POST /skus/{sku_id}/photo")(id, formOf({ photo }));

export const updateSku = send("PATCH /skus/{sku_id}");

export const previewSkuPrice = (id: string, payload: SkuPricePreviewRequest, signal?: AbortSignal) =>
  send("POST /skus/{sku_id}/price-preview", { signal })(id, payload);

export type SkuPhoto = Pick<Sku, "id"> &
  Partial<Pick<Sku, "photo_version" | "photo_storage_key" | "gallery_photo_count">> & { has_photo?: boolean };

export function skuPhotoUrl(sku: SkuPhoto, size: "thumb" | "card", slot?: number): string | undefined {
  // Older list responses lack a version. Their size-specific URLs must revalidate.
  const present = sku.photo_version === undefined
    ? sku.has_photo || sku.photo_storage_key || sku.gallery_photo_count
    : sku.photo_version;
  if (!present) return undefined;
  const query = new URLSearchParams({ size });
  if (slot !== undefined) query.set("slot", String(slot));
  if (sku.photo_version) query.set("v", sku.photo_version);
  return `/api/v1/skus/${sku.id}/photo?${query}`;
}

export type CuratedCatalogueResult = Schema["CuratedCatalogueResult"];
export type CuratedCatalogueScope = "catalogue" | "sku" | "photos";

export const uploadCuratedCatalogue = (
  archive: File,
  dryRun: boolean,
  scope: CuratedCatalogueScope = "catalogue",
) =>
  upload("POST /skus/curated-catalogue")(
    formOf({ archive, dry_run: String(dryRun), scope: scope === "catalogue" ? undefined : scope }),
  );

export type SkuBomLineWrite = Schema["SkuBomLineWrite"];

export const listSkuBom = call("GET /skus/{sku_id}/bom");
export const replaceSkuBom = send("PUT /skus/{sku_id}/bom");

export type CatalogueImportError = Schema["CatalogueImportRowError"];

export type CatalogueImportPreview = Schema["CatalogueImportPreviewResponse"];

export type CatalogueImportCommit = Schema["CatalogueImportCommitResponse"];

export const previewCatalogueImport = upload("POST /imports/preview");
export const commitCatalogueImport = upload("POST /imports/commit");

export type PurchaseOrderStatus = Schema["PurchaseOrderStatus"];

export type PurchaseOrderListItem = WithLiteral<
  Schema["PurchaseOrderListItem"],
  "status",
  PurchaseOrderStatus
>;

export type PurchaseOrder = WithLiteral<Schema["PurchaseOrderResponse"], "status", PurchaseOrderStatus>;

/** An `inbound-orders` workspace row: a PO on water or landed, or received. */
export type WorkspaceInboundOrderRow = WithLiteral<Schema["WorkspaceInboundOrderRow"], "status", PurchaseOrderStatus>;

export type CreatePurchaseOrderPayload = Schema["PurchaseOrderCreate"];

export type InventoryLevel = Schema["InventoryLevel"];

export type InventorySku = Schema["InventorySkuResponse"];

export const PO_STATUS_LABELS: Record<PurchaseOrderStatus, string> = {
  pending_approval: "Pending approval",
  rejected: "Rejected",
  open: "Open",
  on_water: "On water",
  landed: "Landed",
  received: "Received",
};

export type TillTender = Schema["TillSaleCreate"]["tender"];

export type HeldSaleCreate = Schema["HeldSaleCreate"];

/** The signed-in user's open till basket for one showroom. */
export type TillBasket = Schema["TillBasket"];

/** The soonest-freeing reservation on a SKU; names the showroom, never the person. */
export type TillBlockingReservation = Schema["BlockingReservation"];

/** Stock reserved by holders other than the caller's own basket. */
export type TillReservation = Schema["TillReservation"];

export const listTillReservations = (locationId: string, signal?: AbortSignal) =>
  call("GET /till/reservations", { query: { location_id: locationId }, signal })();

/** Whole-basket replace; a stale version is rejected with basket_version_conflict. */
export type TillBasketUpdate = Schema["TillBasketUpdate"];

export const getTillBasket = (locationId: string) =>
  call("GET /till/basket", { query: { location_id: locationId } })();

export const updateTillBasket = send("PUT /till/basket/{basket_id}");

export type HeldSale = Schema["HeldSale"];

export type HeldSaleResume = Schema["HeldSaleResume"];

export const listHeldSales = (locationId: string, signal?: AbortSignal) =>
  call("GET /till/held-sales", { query: { location_id: locationId }, signal })();

export const holdTillSale = send("POST /till/held-sales");

export const updateHeldSaleNote = (id: string, locationId: string, version: number, note: string | null) =>
  send("PATCH /till/held-sales/{held_id}")(id, { location_id: locationId, version, note });

export function resumeTillHeldSale(id: string, payload: HeldSaleResume): Promise<{
  resumed_id: string;
  held_current_id: string | null;
  basket?: TillBasket;
}> {
  return apiFetch(`/till/held-sales/${id}/resume`, {
    method: "POST",
    body: JSON.stringify(payload),
  });
}

export const deleteTillHeldSales = (locationId: string, ids: string[], all: boolean) =>
  send("POST /till/held-sales/delete")({ location_id: locationId, ids, all });

export type TillPriceRequest = Schema["TillPriceRequest"];

// The server's Sale line pricing preview, shared by the till, quotes, invoices and laybys.
export type SalePricePreview = Schema["SalePricePreview"];

export type SaleLinePrice = Schema["SaleLinePrice"];

export type TillSalePayload = Schema["TillSaleCreate"];

export type TillSaleResult = Schema["TillSaleResponse"];

export const previewTillPrices = (payload: TillPriceRequest, signal: AbortSignal) =>
  send("POST /till/price-preview", { signal })(payload);

export const createTillSale = send("POST /till/sales");

export const listPurchaseOrders = (params?: ListParams) =>
  apiFetch<Page<PurchaseOrderListItem>>(`/purchase-orders${queryString(listQuery(params))}`);

export const createPurchaseOrder = send("POST /purchase-orders");
export const updatePurchaseOrderLines = send("PATCH /purchase-orders/{po_id}");
export const createPurchaseOrderLineSku = send("POST /purchase-orders/{po_id}/lines/{line_id}/sku");
export const getPurchaseOrder = call("GET /purchase-orders/{po_id}");

export const downloadPackingSheet = (id: string, poNumber: string): Promise<void> =>
  downloadApiFile(`/api/v1/purchase-orders/${id}/packing-sheet`, `${poNumber}-packing-sheet.pdf`);

export const downloadPurchaseOrder = downloadPdf("GET /purchase-orders/{po_id}/pdf");
export const markOnWater = call("POST /purchase-orders/{po_id}/on-water");
export const landPurchaseOrder = upload("POST /purchase-orders/{po_id}/land");
export const approvePurchaseOrder = call("POST /purchase-orders/{po_id}/approve");
export const rejectPurchaseOrder = call("POST /purchase-orders/{po_id}/reject");

export const receivePurchaseOrder = (payload: {
  purchase_order_id: string;
  location_id: string;
  bin_id?: string;
}) =>
  apiFetch<void>("/receive", {
    method: "POST",
    body: JSON.stringify({
      purchase_order_id: payload.purchase_order_id,
      location_id: payload.location_id,
      bin_id: payload.bin_id?.trim() || undefined,
    }),
  });

export const listInventoryLevels = (skuId?: string) =>
  call("GET /inventory/levels", { query: { sku_id: skuId } })();

export type TransferStatus = Schema["TransferStatus"];

export type Transfer = Schema["TransferResponse"];

/** A `transfers` workspace row: open while draft or in transit. */
export type WorkspaceTransferRow = Schema["WorkspaceTransferRow"];

export type CreateTransferPayload = Schema["TransferCreate"];

export const TRANSFER_STATUS_LABELS: Record<TransferStatus, string> = {
  draft: "Draft",
  in_transit: "In transit",
  received: "Received",
  cancelled: "Cancelled",
};

export const listTransfers = (options?: { status?: TransferStatus; to_location_id?: string }) =>
  call("GET /transfers", {
    query: { status: options?.status, to_location_id: options?.to_location_id?.trim() },
  })();

export const createTransfer = (payload: CreateTransferPayload) =>
  send("POST /transfers")({
    from_location_id: payload.from_location_id,
    to_location_id: payload.to_location_id,
    lines: payload.lines.map((line) => ({
      sku_id: line.sku_id,
      qty: line.qty,
      from_bin_id: line.from_bin_id?.trim() || undefined,
      to_bin_id: line.to_bin_id?.trim() || undefined,
    })),
    notes: payload.notes?.trim() || undefined,
  });

export const dispatchTransfer = call("POST /transfers/{transfer_id}/dispatch");
export const receiveTransfer = send("POST /transfers/{transfer_id}/receive");
export const cancelTransfer = call("POST /transfers/{transfer_id}/cancel");
export const downloadTransferPdf = downloadPdf("GET /transfers/{transfer_id}/pdf");

/** A `picks` workspace row: the raw pick response (not normalised); `is_closed` drives Open / Closed. */
export type WorkspacePickRow = Schema["WorkspacePickRow"];

export const listPicks = (
  sourceType?: string,
  filters: { openOnly?: boolean; excludeStatus?: readonly Schema["PickStatus"][] } = {},
) =>
  call("GET /picks", {
    query: {
      source_type: sourceType as Schema["PickSourceType"],
      open_only: filters.openOnly || undefined,
      exclude_status: [...(filters.excludeStatus ?? [])],
    },
  })().then(normalizePickList);

export const getPick = (id: string) => call("GET /picks/{pick_id}")(id).then(normalizePick);

export const getPickDefaultAllocations = call("GET /picks/{pick_id}/default-allocations");

export const previewPick = (payload: { sku_id: string; qty: number }) =>
  send("POST /picks/preview")(payload).then(normalizePreview);

export const createPick = (payload: CreatePickPayload) => send("POST /picks")(payload).then(normalizePick);

export const updatePick = (id: string, payload: UpdatePickPayload) =>
  send("PATCH /picks/{pick_id}")(id, payload).then(normalizePick);

export const confirmPick = (id: string, confirmSplit?: boolean) =>
  send("POST /picks/{pick_id}/confirm")(id, { confirm_split: confirmSplit || undefined }).then(normalizePick);

export const completePick = (
  id: string,
  payload: { staging_location_id?: string; collect_from_showroom?: boolean } = {},
) =>
  send("POST /picks/{pick_id}/complete")(id, {
    staging_location_id: payload.staging_location_id || undefined,
    collect_from_showroom: payload.collect_from_showroom || undefined,
  }).then(normalizePick);

export const cancelPick = (id: string) => call("POST /picks/{pick_id}/cancel")(id).then(normalizePick);

export const downloadPickPdf = downloadPdf("GET /picks/{pick_id}/pdf", "open");

export type StocktakeStatus = Schema["StocktakeStatus"];

export type StocktakeLine = Schema["StocktakeLineResponse"];

export type StocktakeSummary = Schema["StocktakeResponse"];

export type Stocktake = Schema["StocktakeResponse"];

export const STOCKTAKE_STATUS_LABELS: Record<StocktakeStatus, string> = {
  in_progress: "In progress",
  completed: "Completed",
  cancelled: "Cancelled",
};

export const listStocktakes = (options?: { status?: StocktakeStatus; limit?: number }) =>
  call("GET /stocktakes", { query: { include_lines: false, status: options?.status, limit: options?.limit } })();

export const startStocktake = (payload: { location_id: string; category?: string }) =>
  send("POST /stocktakes")({ location_id: payload.location_id, category: payload.category?.trim() || undefined });

export const getStocktake = call("GET /stocktakes/{stocktake_id}");
export const patchStocktakeLine = send("PATCH /stocktakes/{stocktake_id}/lines/{line_id}");
export const lookupStocktakeBarcode = send("POST /stocktakes/{stocktake_id}/lookup");
export const completeStocktake = call("POST /stocktakes/{stocktake_id}/complete");
export const cancelStocktake = call("POST /stocktakes/{stocktake_id}/cancel");

export type AdjustmentReason = Schema["StockAdjustmentReason"];

export type AdjustmentStatus = Schema["StockAdjustmentStatus"];

export type AdjustmentLine = Schema["StockAdjustmentLineResponse"];

export type AdjustmentSummary = Schema["StockAdjustmentResponse"];

export type Adjustment = Schema["StockAdjustmentResponse"];

export const ADJUSTMENT_REASON_LABELS: Record<AdjustmentReason, string> = {
  opening: "Opening Stock (Equity)",
  damage: "Damage / Breakage (Expense)",
  theft: "Theft / Shrinkage (Expense)",
  count_fix: "Count Fix (COGS)",
  write_off: "Write-off (Expense)",
};

export const ADJUSTMENT_REASONS: AdjustmentReason[] = [
  "opening",
  "damage",
  "theft",
  "count_fix",
  "write_off",
];

export const ADJUSTMENT_STATUS_LABELS: Record<AdjustmentStatus, string> = {
  draft: "Draft",
  completed: "Completed",
  cancelled: "Cancelled",
};

export type CreateAdjustmentPayload = Schema["StockAdjustmentCreate"];

export type CreateAdjustmentLinePayload = Schema["StockAdjustmentLineCreate"];

export const listAdjustments = () => call("GET /adjustments", { query: { include_lines: false } })();

export const createAdjustment = (payload: CreateAdjustmentPayload) =>
  send("POST /adjustments")({
    location_id: payload.location_id,
    reason: payload.reason,
    notes: payload.notes?.trim() || undefined,
  });

export const getAdjustment = call("GET /adjustments/{adjustment_id}");

export const addAdjustmentLine = (adjustmentId: string, payload: CreateAdjustmentLinePayload) =>
  send("POST /adjustments/{adjustment_id}/lines")(adjustmentId, {
    sku_id: payload.sku_id,
    qty_delta: payload.qty_delta,
    unit_cost_zar: String(payload.unit_cost_zar ?? "").trim() || undefined,
  });

export const patchAdjustmentLine = (
  adjustmentId: string,
  lineId: string,
  payload: { qty_delta?: number; unit_cost_zar?: string },
) =>
  send("PATCH /adjustments/{adjustment_id}/lines/{line_id}")(adjustmentId, lineId, {
    qty_delta: payload.qty_delta,
    unit_cost_zar: payload.unit_cost_zar?.trim() || undefined,
  });

export const deleteAdjustmentLine = call("DELETE /adjustments/{adjustment_id}/lines/{line_id}");
export const completeAdjustment = call("POST /adjustments/{adjustment_id}/complete");
export const cancelAdjustment = call("POST /adjustments/{adjustment_id}/cancel");

export type AccountType = Schema["AccountType"];

export type TaxTreatment = Schema["TaxTreatment"];

export type AccountOption = Schema["AccountOption"];

export type Account = Schema["AccountResponse"];

export type CreateAccountPayload = Schema["AccountCreate"];

export const ACCOUNT_TYPES: { value: AccountType; label: string }[] = [
  { value: "asset", label: "Asset" },
  { value: "liability", label: "Liability" },
  { value: "equity", label: "Equity" },
  { value: "income", label: "Income" },
  { value: "expense", label: "Expense" },
];

export const TAX_TREATMENTS: { value: TaxTreatment; label: string }[] = [
  { value: "vat15", label: "VAT at the team's rate" },
  { value: "none", label: "None" },
];

export function defaultTaxTreatment(type: AccountType): TaxTreatment {
  return type === "income" || type === "expense" ? "vat15" : "none";
}

export function taxTreatmentLabel(value: TaxTreatment): string {
  return TAX_TREATMENTS.find((entry) => entry.value === value)?.label ?? value;
}

export const listAccountOptions = call("GET /accounts/options");
export const createAccount = send("POST /accounts");
export const updateAccount = send("PATCH /accounts/{account_id}");

export type CategoryMap = Schema["CategoryAccountMapResponse"];

export type UpsertCategoryMapPayload = Schema["CategoryAccountMapUpsert"];

export const listCategoryMaps = call("GET /category-maps");
export const upsertCategoryMap = send("PUT /category-maps");

export type InvoiceLine = Schema["InvoiceLineResponse"];

export type InvoiceListItem = Schema["InvoiceListItem"];

/** Where an invoice was made; Cin7 history is "imported". */
export type InvoiceSource = "till" | "manual" | "imported";

export type Invoice = Schema["InvoiceResponse"];

export type CreateInvoiceLinePayload = Schema["InvoiceLineCreate"];

export type InvoiceSummary = Schema["InvoiceSummary"];

export const getInvoiceSummary = call("GET /invoices/summary");

/** The invoice cart priced as creating it would: one preview line per request line, in order. */
export const previewInvoicePrices = (
  payload: { customer_id: string; lines: CreateInvoiceLinePayload[] },
  signal: AbortSignal,
) => send("POST /invoices/preview", { signal })(payload);

/** The invoices list for one customer, archived invoices included. */
export function customerInvoicesHref(customerName: string): string {
  const filters = [{ field: "customer_name", operator: "eq", value: customerName }];
  return `/invoices?lifecycle=all&filters=${encodeURIComponent(JSON.stringify(filters))}`;
}

export const invoiceAction = (id: string, action: "archive" | "restore") =>
  call(`POST /invoices/{invoice_id}/${action}`)(id);

export const listInvoices = (params?: ListParams) => call("GET /invoices", { query: listQuery(params) })();

export const createInvoice = send("POST /invoices");
export const getInvoice = call("GET /invoices/{invoice_id}");

/** Longest printed or internal note the API accepts. */
export const INVOICE_NOTE_MAX = 2000;

/** Only the internal note changes after issue; blank clears it. */
export const updateInvoiceNote = (id: string, noteInternal: string) =>
  send("PATCH /invoices/{invoice_id}")(id, { note_internal: noteInternal });

/** Credit the sale to a colleague (commission); null removes the colleague. */
export const updateInvoiceSalesStaff = (id: string, salesStaffId: string | null) =>
  send("PATCH /invoices/{invoice_id}")(id, { sales_staff_id: salesStaffId });

export type SalesStaff = Schema["SalesStaffResponse"];

export type SalesStaffOption = Pick<SalesStaff, "id" | "name" | "short_name">;

export const listSalesStaff = (status: "active" | "inactive" | "all" = "all") =>
  call("GET /sales-staff", { query: { status } })();

/** Active colleagues' names for the till and invoices (no rates). */
export const listSalesStaffOptions = call("GET /sales-staff/options");
export const createSalesStaff = send("POST /sales-staff");
export const updateSalesStaff = send("PATCH /sales-staff/{staff_id}");

/** Only for a colleague no invoice or quote names (409 otherwise). */
export const deleteSalesStaff = call("DELETE /sales-staff/{staff_id}");

export type CommissionRow = Schema["CommissionRow"];

export type CommissionReport = Schema["CommissionReport"];

/** month: YYYY-MM. */
export const getCommissionReport = (month: string) => call("GET /reports/commission", { query: { month } })();

export type RepeatingInvoice = Schema["RepeatingInvoiceResponse"];

export type CreateRepeatingInvoicePayload = Schema["RepeatingInvoiceCreate"];

export const createRepeatingInvoice = send("POST /repeating-invoices");
export const updateRepeatingInvoice = send("PATCH /repeating-invoices/{schedule_id}");
export const deleteRepeatingInvoice = call("DELETE /repeating-invoices/{schedule_id}");

export const runRepeatingInvoice = (id: string, expectedNextDate: string) =>
  send("POST /repeating-invoices/{schedule_id}/run")(id, { expected_next_date: expectedNextDate });

export const downloadInvoicePdf = downloadPdf("GET /invoices/{invoice_id}/pdf");

export type CreditNote = Schema["CreditNoteResponse"];

export const listCreditNotes = (params?: ListParams & { invoiceIds?: string[] }) =>
  call("GET /credit-notes", {
    query: {
      ...listQuery(params),
      invoice_id: [params?.invoice_id, ...(params?.invoiceIds ?? [])].filter((id) => id !== undefined),
    },
  })();

export const createCreditNote = send("POST /credit-notes");
export const downloadCreditNotePdf = downloadPdf("GET /credit-notes/{credit_note_id}/pdf");
export const downloadLaybyPdf = downloadPdf("GET /laybys/{layby_id}/pdf");

export type BillApprovalStatus = "draft" | "awaiting_approval" | "approved";

/** Approval first, then settlement. Imported Cin7 bills are "unknown". */
export type BillStatus =
  | "draft"
  | "awaiting_approval"
  | "unpaid"
  | "partially_paid"
  | "overdue"
  | "paid"
  | "void"
  | "unknown";

export type BillAttachment = Schema["BillAttachmentResponse"];

export type BillListItem = Schema["BillListItem"];

export type Bill = Schema["BillResponse"];

export type BillSummary = Schema["BillSummary"];

export const createBill = send("POST /bills");
export const getBill = call("GET /bills/{bill_id}");
export const getBillSummary = call("GET /bills/summary");

/** Any bill can change its due date and notes; the rest only before approval. */
export const updateBill = send("PATCH /bills/{bill_id}");

/** Accounts a bill line may be posted to: 1300 Inventory and the team's expense and asset accounts. */
export const listBillAccounts = call("GET /bills/accounts");

/** Deletes a bill that was never approved. */
export const discardDraftBill = call("DELETE /bills/{bill_id}");

export const billAction = (id: string, action: "submit" | "approve" | "archive" | "restore" | "void") =>
  call(`POST /bills/{bill_id}/${action}`)(id);

export const uploadBillAttachment = (id: string, file: File) =>
  upload("POST /bills/{bill_id}/attachments")(id, formOf({ file }));

export const downloadBillAttachment = (billId: string, attachment: BillAttachment): Promise<void> =>
  downloadApiFile(`/api/v1/bills/${billId}/attachments/${attachment.id}`, attachment.filename);

export const deleteBillAttachment = call("DELETE /bills/{bill_id}/attachments/{attachment_id}");

export type PaymentDirection = "in" | "out";

export type PaymentMethod = "eft" | "card" | "cash" | "other";

export type Payment = Schema["PaymentResponse"];

export type PaymentOpenDocument = Schema["PaymentOpenDocument"];

export type PaymentSummary = Schema["PaymentSummary"];

export const listOpenPaymentDocuments = (direction: PaymentDirection) =>
  call("GET /payments/open-documents", { query: { direction } })();

export const getPaymentSummary = call("GET /payments/summary");

export const voidPayment = (id: string, reason: string) => send("POST /payments/{payment_id}/void")(id, { reason });

export type PaymentAllocation = Schema["PaymentAllocationResponse"];

export async function listPayments(params?: ListParams): Promise<Page<Payment>> {
  const page = await call("GET /payments", { query: listQuery(params) })();
  if (!params?.invoice_id && !params?.bill_id) return page;
  // Document pages show the portion of a receipt applied to that document.
  const items = page.items.map((payment) => {
    const allocations = (payment.allocations ?? []).filter((row) =>
      !row.reversed_at && (params.invoice_id ? row.invoice_id === params.invoice_id : row.bill_id === params.bill_id)
    );
    if (!allocations.length) return payment;
    const total = (key: "amount" | "amount_zar" | "fx_gain_loss_zar") =>
      (allocations.reduce((sum, row) => sum + Math.round(Number(row[key]) * 100), 0) / 100).toFixed(2);
    return {
      ...payment,
      amount: total("amount"),
      amount_zar: total("amount_zar"),
      fx_gain_loss_zar: total("fx_gain_loss_zar"),
    };
  });
  return { ...page, items };
}

export const applyMoneyOnAccount = send("POST /payments/{payment_id}/apply-on-account");
export const undoMoneyOnAccountApplication = call("POST /payments/{payment_id}/allocations/{allocation_id}/reverse");

export type BooksDocumentType = Schema["BooksDocumentType"];

export type BooksEvent = Schema["BooksEventResponse"];

export const listBooksEvents = (documentType: BooksDocumentType, documentId: string) =>
  call("GET /books-events", { query: { document_type: documentType, document_id: documentId } })();

export const createPayment = send("POST /payments");
export const downloadPaymentPdf = downloadPdf("GET /payments/{payment_id}/pdf");

export type JournalStatus = Schema["JournalStatus"];

export type JournalDocumentType =
  | "invoice"
  | "credit_note"
  | "bill"
  | "payment"
  | "stock_adjustment"
  | "manual";

export type Journal = Schema["JournalResponse"];

export type CreateJournalLinePayload = Schema["JournalLineCreate"];

export type CreateJournalPayload = Schema["JournalCreate"];

export type JournalListItem = Schema["JournalListItem"];

export const getJournal = call("GET /journals/{journal_id}");

export function createJournal(payload: CreateJournalPayload): Promise<Journal> {
  const entryDate = payload.entry_date.trim();
  if (!entryDate) {
    throw new ApiError(400, "Entry date is required");
  }
  return send("POST /journals")({
    entry_date: entryDate,
    source: payload.source?.trim() || "manual",
    lines: payload.lines,
    memo: payload.memo?.trim() || undefined,
    status: payload.status || undefined,
  });
}

export const postJournal = call("POST /journals/{journal_id}/post");

/** Drafts only: replaces the date, narration and lines. */
export const updateJournal = (id: string, payload: Pick<CreateJournalPayload, "entry_date" | "memo" | "lines">) =>
  send("PATCH /journals/{journal_id}")(id, payload);

export const deleteJournal = call("DELETE /journals/{journal_id}");
export const voidJournal = call("POST /journals/{journal_id}/void");

export type JournalImportPreview = Schema["JournalImportPreviewResponse"];

export const previewJournalImport = (file: File) => upload("POST /journal-imports/preview")(formOf({ file }));

/** Posts one journal per date in the file, all or nothing. */
export const commitJournalImport = (file: File) => upload("POST /journal-imports/commit")(formOf({ file }));

export type BankDocumentSuggestion = Schema["BankDocumentSuggestion"];

export type BankImportLine = Schema["BankImportLineResponse"];

export type BankMatchCandidates = Schema["BankMatchCandidates"];

export type AutoMatchPreviewItem = Schema["AutoMatchPreviewItem"];

export type BankRule = Schema["BankRuleResponse"];

export type BankImport = Schema["BankImportResponse"];

export type BankImportSummary = Schema["BankImportSummary"];
export type BankStatementBalance = Schema["BankStatementBalance"];
export type BankStatementClosing = Schema["BankStatementClosing"];

export type BankUnmatchedCount = Schema["BankUnmatchedCount"];

export type BankMatchTarget = { payment_id: string } | { journal_id: string };

export type AgedLine = Schema["AgedLine"];

export type AgedReport = Schema["AgedReport"];

export type Vat201Draft = Schema["Vat201Draft"];

export const listBankImports = call("GET /bank-imports");
export const getBankImport = call("GET /bank-imports/{import_id}");

export const getBankStatementBalance = (accountId: string, signal: AbortSignal) =>
  call("GET /bank-imports/statement-balance", { query: { account_id: accountId }, signal })();

export const updateBankStatementClosing = send("PATCH /bank-imports/{import_id}/statement-closing");
export const deleteBankImport = call("DELETE /bank-imports/{import_id}");

export const setBankLineExclusion = (importId: string, lineId: string, excluded: boolean) =>
  send("PATCH /bank-imports/{import_id}/lines/{line_id}/exclusion")(importId, lineId, { excluded });

export const listUnmatchedCounts = call("GET /bank-imports/unmatched-counts");

export const listUnmatchedLines = (accountId?: string, signal?: AbortSignal) =>
  call("GET /bank-imports/unmatched-lines", { query: { account_id: accountId?.trim() }, signal })();

export const listBankMatchCandidates = (importId: string, lineId: string, signal: AbortSignal) =>
  call("GET /bank-imports/{import_id}/lines/{line_id}/match-candidates", { signal })(importId, lineId);

export const uploadBankImport = (file: File, accountId?: string, closing?: BankStatementClosing) =>
  upload("POST /bank-imports")(
    formOf({
      file,
      account_id: accountId?.trim() || undefined,
      closing_balance_zar: closing?.closing_balance_zar?.toString(),
      closing_date: closing?.closing_date ?? undefined,
    }),
  );

export function matchBankLine(importId: string, lineId: string, target: BankMatchTarget): Promise<BankImportLine> {
  if ("payment_id" in target === "journal_id" in target) {
    throw new ApiError(400, "Provide exactly one of payment_id or journal_id");
  }
  return send("POST /bank-imports/{import_id}/lines/{line_id}/match")(importId, lineId, target);
}

export const matchBankDocument = (
  importId: string,
  lineId: string,
  target: ({ invoice_id: string } | { bill_id: string }) & {
    difference_account_id?: string;
    foreign_amount?: string;
  },
) => send("POST /bank-imports/{import_id}/lines/{line_id}/match-document")(importId, lineId, target);

export const splitBankLine = (
  importId: string,
  lineId: string,
  allocations: Array<{ invoice_id?: string; bill_id?: string; amount: string }>,
) => send("POST /bank-imports/{import_id}/lines/{line_id}/split")(importId, lineId, { allocations });

export const previewAutoMatch = (accountId?: string) =>
  call("POST /bank-imports/auto-match/preview", { query: { account_id: accountId } })();

export const confirmAutoMatch = (matches: AutoMatchPreviewItem[]) =>
  send("POST /bank-imports/auto-match/confirm")({
    line_ids: matches.map((item) => item.line_id),
    expected_targets: Object.fromEntries(matches.map(({ line_id, kind, document_id }) =>
      [line_id, { kind, document_id }],
    )),
  });

export const listBankRules = (bankAccountId?: string) =>
  call("GET /bank-rules", { query: { bank_account_id: bankAccountId?.trim() } })();

export const createBankRule = send("POST /bank-rules");
export const deleteBankRule = call("DELETE /bank-rules/{rule_id}");

export const applyRule = (importId: string, lineId: string, ruleId: string) =>
  send("POST /bank-imports/{import_id}/lines/{line_id}/apply-rule")(importId, lineId, { rule_id: ruleId });

export const recodeLine = (importId: string, lineId: string, accountId: string) =>
  send("POST /bank-imports/{import_id}/lines/{line_id}/recode")(importId, lineId, { account_id: accountId });

export const createBankLineJournal = send("POST /bank-imports/{import_id}/lines/{line_id}/journal");
export const unmatchBankLine = call("POST /bank-imports/{import_id}/lines/{line_id}/unmatch");

/** Blank report dates fall back to today and, for a range, the first of this month. */
const orToday = (value: string) => value.trim() || localIsoDate();
const reportRange = (fromDate: string, toDate: string) => ({
  from: fromDate.trim() || `${localIsoDate().slice(0, 7)}-01`,
  to: orToday(toDate),
});

type CsvReport = Extract<BodylessRoute, `GET /reports/${string}/csv`> extends `GET /reports/${infer Name}/csv` ? Name : never;

/** Saves a report that has no dates, named with today's. */
const downloadTodayCsv = (report: CsvReport) => (): Promise<void> =>
  downloadApiFile(`/api/v1/reports/${report}/csv`, `${report}-${localIsoDate()}.csv`);

const downloadRangeCsv = (report: CsvReport, fromDate: string, toDate: string, source?: string): Promise<void> => {
  const range = reportRange(fromDate, toDate);
  return downloadApiFile(
    `/api/v1/reports/${report}/csv${queryString({ ...range, source })}`,
    `${report}-${range.from}-to-${range.to}.csv`,
  );
};

export const getAgedAr = (asOf: string) => call("GET /reports/aged-ar", { query: { as_of: orToday(asOf) } })();

export const getAgedAp = (asOf: string) => call("GET /reports/aged-ap", { query: { as_of: orToday(asOf) } })();

export const getBalanceSheet = (asOf: string) =>
  call("GET /reports/balance-sheet", { query: { as_of: orToday(asOf) } })();

export type Vat201Period = Schema["Vat201PeriodResponse"];

export type CreateVat201PeriodPayload = Schema["Vat201PeriodCreate"];

export const listVat201Periods = call("GET /vat201/periods");

export const createVat201Period = (payload: CreateVat201PeriodPayload) =>
  send("POST /vat201/periods")(requirePeriod(payload));

export const getVat201Period = call("GET /vat201/periods/{period_id}");

export const lockVat201Period = (id: string, options?: { lock_books?: boolean }) =>
  send("POST /vat201/periods/{period_id}/lock")(id, { lock_books: options?.lock_books || undefined });

export const reopenVat201Period = (id: string, reason: string) =>
  send("POST /vat201/periods/{period_id}/reopen")(id, { reason: requireReason(reason) });

function requirePeriod(payload: { period_from: string; period_to: string }) {
  const period_from = payload.period_from.trim();
  const period_to = payload.period_to.trim();
  if (!period_from || !period_to) {
    throw new ApiError(400, "period_from and period_to are required");
  }
  return { period_from, period_to };
}

function requireReason(reason: string): string {
  const trimmed = reason.trim();
  if (!trimmed) {
    throw new ApiError(400, "reason is required");
  }
  return trimmed;
}

const downloadVat201PeriodFile = (kind: "csv" | "pdf") => (id: string): Promise<void> =>
  downloadApiFile(`/api/v1/vat201/periods/${id}/${kind}`, `vat201-period-${id}.${kind}`);

export const downloadVat201PeriodCsv = downloadVat201PeriodFile("csv");
export const downloadVat201PeriodPdf = downloadVat201PeriodFile("pdf");

export type StockValuationLine = Schema["StockValuationLine"];

export type AgedStockLine = Schema["AgedStockLine"];

export type AgedStockReport = Schema["AgedStockReport"];

export type SalesBySkuLine = Schema["SalesBySkuLine"];

export type JournalReportLine = Schema["JournalReportLine"];

export type JournalReportEntry = Schema["JournalReportEntry"];

export type JournalReport = Schema["JournalReport"];

export const getStockValuation = call("GET /reports/stock-valuation");
export const getAgedStock = call("GET /reports/aged-stock");

export const getSalesBySku = (fromDate: string, toDate: string) =>
  call("GET /reports/sales-by-sku", { query: reportRange(fromDate, toDate) })();

export const getSalesVat = (fromDate: string, toDate: string) =>
  call("GET /reports/sales-vat", { query: reportRange(fromDate, toDate) })();

export type AbcClass = "A" | "B" | "C";

export type SkuCriticalityLine = WithLiteral<Schema["SkuCriticalityLine"], "abc_class", AbcClass>;

type SkuCriticalityCategoryLine = WithLiteral<Schema["SkuCriticalityCategoryLine"], "abc_class", AbcClass>;

export type SkuCriticalityReport = Omit<Schema["SkuCriticalityReport"], "lines" | "categories"> & {
  lines: SkuCriticalityLine[];
  categories: SkuCriticalityCategoryLine[];
};

export const getSkuCriticality = (fromDate: string, toDate: string) =>
  apiFetch<SkuCriticalityReport>(`/reports/sku-criticality${queryString(reportRange(fromDate, toDate))}`);

export type SupplierLeadTimeRow = Schema["SupplierLeadTimeLine"];

export type SkuLeadTimeRow = Schema["SkuLeadTimeLine"];

export const getSupplierLeadTimes = async () => ({ rows: (await call("GET /reports/supplier-lead-times")()).lines });

export const getSkuLeadTimes = async (skuId?: string) => ({
  rows: (await call("GET /reports/sku-lead-times", { query: { sku_id: skuId } })()).lines,
});

export const downloadStockValuationCsv = downloadTodayCsv("stock-valuation");
export const downloadAgedStockCsv = downloadTodayCsv("aged-stock");

export const downloadSalesBySkuCsv = (from: string, to: string) => downloadRangeCsv("sales-by-sku", from, to);

export const downloadSkuCriticalityCsv = (from: string, to: string) => downloadRangeCsv("sku-criticality", from, to);

export const downloadSalesVatCsv = (from: string, to: string) => downloadRangeCsv("sales-vat", from, to);

export const downloadSupplierLeadTimesCsv = downloadTodayCsv("supplier-lead-times");
export const downloadSkuLeadTimesCsv = downloadTodayCsv("sku-lead-times");

export const getTrialBalance = (asOf: string) =>
  call("GET /reports/trial-balance", { query: { as_of: orToday(asOf) } })();

export const getJournalsReport = (fromDate: string, toDate: string, source?: string) =>
  call("GET /reports/journals", { query: { ...reportRange(fromDate, toDate), source: source?.trim() } })();

export const downloadTrialBalanceCsv = (asOf: string): Promise<void> => {
  const date = orToday(asOf);
  return downloadApiFile(
    `/api/v1/reports/trial-balance/csv${queryString({ as_of: date })}`,
    `trial-balance-${date}.csv`,
  );
};

export const downloadJournalsCsv = (from: string, to: string, source?: string) =>
  downloadRangeCsv("journals", from, to, source?.trim());

export const downloadCashSummaryCsv = (from: string, to: string) => downloadRangeCsv("cash-summary", from, to);

export type SearchResponse = Schema["SearchResponse"];

export type DocumentSequence = Schema["DocumentSequenceResponse"];

export type AppSettings = Schema["SettingsResponse"];

export type UnitCostAuditEntry = Schema["UnitCostAuditResponse"];

const withPickSettings = (raw: AppSettings): AppSettings => ({ ...raw, ...normalizePickSettings(raw) });

export type HomePerformance = Schema["HomePerformanceResponse"];

export const getHomePerformance = (days: 7 | 30, locationId: string, signal?: AbortSignal) =>
  call("GET /home/performance", { query: { days: `${days}`, location_id: locationId }, signal })();

export function searchAll(q: string, signal?: AbortSignal): Promise<SearchResponse> {
  return apiFetch<SearchResponse>(`/search?q=${encodeURIComponent(q)}`, { signal });
}

export const getSettings = () => call("GET /settings")().then(withPickSettings);

export const updateSettings = (payload: Schema["SettingsUpdate"]) =>
  send("PATCH /settings")(payload).then(withPickSettings);

export const uploadCompanyLogo = (file: File) =>
  upload("POST /settings/logo")(formOf({ logo: file })).then(withPickSettings);

export function settingsLogoUrl(): string {
  return "/api/v1/settings/logo";
}

export const getDocumentTemplate = call("GET /settings/document-template");

export const saveDocumentTemplate = (template: import("./document-template").DocumentTemplate) =>
  send("PUT /settings/document-template")(template);

/** The draft template printed as a real PDF; sample data unless a document id is given. */
export async function previewDocumentTemplate(
  payload: {
    template: import("./document-template").DocumentTemplate;
    kind: import("./document-template").DocumentKind;
    sample_id: string | null;
  },
  signal?: AbortSignal,
): Promise<Blob> {
  const path = "/api/v1/settings/document-template/preview";
  const response = await staffFetch(path, {
    method: "POST",
    credentials: "include",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(payload),
    signal,
  });
  if (!response.ok) {
    throw new ApiError(
      response.status,
      formatHttpError(callName("POST", path), response.status, response.statusText, await parseErrorMessage(response)),
    );
  }
  return response.blob();
}

export type BooksPeriod = Schema["BooksPeriodResponse"];

export type BooksPeriodDetail = Schema["BooksPeriodDetailResponse"];

export type CreateBooksPeriodPayload = Schema["BooksPeriodCreate"];

export const listBooksPeriods = call("GET /books-periods");
export const getBooksPeriod = call("GET /books-periods/{period_id}");

export const createBooksPeriod = (payload: CreateBooksPeriodPayload) =>
  send("POST /books-periods")(requirePeriod(payload));

export const lockBooksPeriod = call("POST /books-periods/{period_id}/lock");

export const reopenBooksPeriod = (id: string, reason: string) =>
  send("POST /books-periods/{period_id}/reopen")(id, { reason: requireReason(reason) });

export type AuditEvent = Schema["AuditEventItem"];

export const listCostAudit = (skuId: string, locationId?: string) =>
  call("GET /skus/{sku_id}/cost-audit", { query: { location_id: locationId } })(skuId);

export const correctUnitCost = send("PATCH /skus/{sku_id}/unit-cost");

export type StockReturnReason = Schema["StockReturnReason"];

export type StockReturnDisposition = Schema["StockReturnDisposition"];

export type StockReturnStatus = Schema["StockReturnStatus"];

export type CreateStockReturnPayload = Schema["StockReturnCreate"];

export const RETURN_REASON_LABELS: Record<StockReturnReason, string> = {
  damaged: "Damaged",
  unwanted: "Unwanted",
  wrong_item: "Wrong item",
  other: "Other",
};

export const RETURN_REASONS: StockReturnReason[] = [
  "damaged",
  "unwanted",
  "wrong_item",
  "other",
];

export const RETURN_DISPOSITION_LABELS: Record<StockReturnDisposition, string> = {
  restock: "Restock",
  write_off: "Write-off",
};

export type StockReturnListItem = Schema["StockReturnListItem"];

export const createReturn = (payload: CreateStockReturnPayload) =>
  send("POST /returns")({
    invoice_id: payload.invoice_id,
    location_id: payload.location_id,
    reason: payload.reason,
    disposition: payload.disposition,
    lines: payload.lines,
    notes: payload.notes?.trim() || undefined,
  });

export const completeReturn = call("POST /returns/{return_id}/complete");
export const cancelReturn = call("POST /returns/{return_id}/cancel");

export type LaybyTender = "cash" | "card";

export type LaybyListItem = Schema["LaybyListItem"];

export type Layby = Schema["LaybyResponse"];

export type CreateLaybyPayload = Schema["LaybyCreate"];

export const listLaybys = (params?: ListParams) =>
  apiFetch<Page<LaybyListItem>>(`/laybys${queryString(listQuery(params))}`);

export const getLayby = call("GET /laybys/{layby_id}");

export const createLayby = (payload: CreateLaybyPayload) =>
  send("POST /laybys")({
    customer_id: payload.customer_id,
    location_id: payload.location_id,
    due_date: payload.due_date,
    hold_stock: payload.hold_stock,
    deposit_amount: payload.deposit_amount,
    tender: payload.tender,
    lines: payload.lines,
    notes: payload.notes?.trim() || undefined,
  });

/** The layby cart priced exactly as creating it would. */
export const previewLaybyPrices = (payload: Schema["LaybyPreviewRequest"], signal?: AbortSignal) =>
  send("POST /laybys/preview", { signal })(payload);

export const addLaybyPayment = send("POST /laybys/{layby_id}/payments");
export const completeLayby = call("POST /laybys/{layby_id}/complete");
export const cancelLayby = call("POST /laybys/{layby_id}/cancel");

/** What staff see: open quotes past their date read as expired. */
export type QuoteState = "open" | "expired" | "converted" | "accepted" | "cancelled";

export type QuoteListItem = WithLiteral<Schema["QuoteListItem"], "state", QuoteState>;

export type Quote = Schema["QuoteResponse"];

export type QuoteLinePayload = Schema["QuoteLineCreate"];

export type CreateQuotePayload = Schema["QuoteCreate"];

export type SalesOrderStatus = Schema["SalesOrderStatus"];

export type SalesOrderLine = Schema["SalesOrderLineResponse"];

export type SalesOrderListItem = Schema["SalesOrderListItem"];

export type SalesOrder = Schema["SalesOrderResponse"];

export const listQuotes = (params?: ListParams) =>
  apiFetch<Page<QuoteListItem>>(`/quotes${queryString(listQuery(params))}`);

export const getQuote = call("GET /quotes/{quote_id}");
export const createQuote = send("POST /quotes");

/** A fresh open quote with the same customer, lines, notes and colleague, at today's dates. */
export async function duplicateQuote(id: string): Promise<Quote> {
  const quote = await getQuote(id);
  return createQuote({
    customer_id: quote.customer_id,
    lines: quote.lines.map((line) => ({
      sku_id: line.sku_id,
      qty: line.qty,
      discount_percent: line.discount_percent,
    })),
    notes: quote.notes,
    internal_note: quote.internal_note,
    sales_staff_id: quote.sales_staff_id,
  });
}

/** Replaces the whole quote; omitted notes, validity or colleague are cleared. */
export const replaceQuote = send("PUT /quotes/{quote_id}");

/** Only quotes that were never converted. */
export const deleteQuote = call("DELETE /quotes/{quote_id}");

/** The quote cart priced exactly as saving it would; an edited quote keeps its saved prices. */
export const previewQuotePrices = (
  payload: { customer_id: string; lines: QuoteLinePayload[]; quote_id?: string },
  signal: AbortSignal,
) => send("POST /quotes/preview", { signal })(payload);

export const downloadQuotePdf = downloadPdf("GET /quotes/{quote_id}/pdf");

/** Opens the saved quote's PDF in a new tab. */
export const previewQuotePdf = downloadPdf("GET /quotes/{quote_id}/pdf", "open");
export const markQuoteSent = call("POST /quotes/{quote_id}/mark-sent");

/** Creates the sales order (copying the quote's lines) and returns it. */
export const acceptQuote = send("POST /quotes/{quote_id}/accept");
export const cancelQuote = call("POST /quotes/{quote_id}/cancel");

export const listSalesOrders = (params?: ListParams) =>
  apiFetch<Page<SalesOrderListItem>>(`/orders${queryString(listQuery(params))}`);

export const getSalesOrder = call("GET /orders/{sales_order_id}");
export const confirmSalesOrder = send("POST /orders/{sales_order_id}/confirm");

export const addSalesOrderPayment = (id: string, payload: { amount: string; tender: "cash" | "eft" }) =>
  send("POST /orders/{sales_order_id}/payments")(id, payload);

export const remainderInvoiceSalesOrder = call("POST /orders/{sales_order_id}/invoice");
export const cancelSalesOrder = call("POST /orders/{sales_order_id}/cancel");

export type StorefrontHandoff = Schema["StorefrontHandoffResponse"];

export const listStorefrontHandoffs = call("GET /storefront/orders");
export const retryStorefrontHandoff = call("POST /storefront/orders/{handoff_id}/retry");

export const updateStorefrontCollectionStatus = (id: string, status: "ready_for_collection" | "collected") =>
  send("PATCH /storefront/orders/{handoff_id}/collection-status")(id, { status });

export type StorefrontRefund = Schema["StorefrontRefundResponse"];

export type StorefrontRefundStatus = Schema["StorefrontRefundStatusResponse"];

export const getStorefrontRefundStatus = call("GET /storefront/orders/{handoff_id}/refunds");
export const requestStorefrontRefund = send("POST /storefront/orders/{handoff_id}/refunds");

export type PortalMe = Schema["PortalMeResponse"];

export type PortalCatalogueItem = Schema["PortalCatalogueItem"];

export type PortalAccess = {
  id: string;
  organisation_id: string;
  organisation_name: string;
  customer_id: string;
  customer_name: string;
  email: string;
  url: string;
};
export type CustomerPortalAccess = PortalAccess & { status: "active" | "revoked" };
export type PortalInvitation = {
  id: string;
  email: string;
  expires_at: string;
  status: "pending" | "accepted" | "revoked" | "expired";
};
export type CreatedPortalInvitation = PortalInvitation & { invitation_url: string };

export const portalLogout = call("POST /portal/logout");
export function listPortalOrganisations(): Promise<PortalAccess[]> {
  return apiFetch("/portal/organisations");
}
export function acceptPortalInvitation(token: string): Promise<PortalAccess> {
  return apiFetch("/portal/invitations/accept", { method: "POST", body: JSON.stringify({ token }) });
}
function portalAccessHeaders(accessId: string): HeadersInit {
  if (!accessId) throw new Error("Choose a trade account first.");
  return { "X-Firstout-Portal-Access": accessId };
}
export function getPortalMe(accessId: string): Promise<PortalMe> {
  return apiFetch("/portal/me", { headers: portalAccessHeaders(accessId) });
}
export function listPortalCatalogue(accessId: string): Promise<PortalCatalogueItem[]> {
  return apiFetch("/portal/catalogue", { headers: portalAccessHeaders(accessId) });
}
export function placePortalOrder(accessId: string, payload: {
  lines: { sku_id: string; qty: number; notes?: string }[];
  notes?: string;
}): Promise<SalesOrder> {
  return apiFetch("/portal/orders", { method: "POST", headers: portalAccessHeaders(accessId), body: JSON.stringify(payload) });
}
export function createPortalInvitation(customerId: string, email: string): Promise<CreatedPortalInvitation> {
  return apiFetch(`/customers/${customerId}/portal-invitations`, { method: "POST", body: JSON.stringify({ email }) });
}
export function listPortalInvitations(customerId: string): Promise<PortalInvitation[]> {
  return apiFetch(`/customers/${customerId}/portal-invitations`);
}
export const revokePortalInvitation = call("DELETE /customers/{customer_id}/portal-invitations/{invitation_id}");
export function listCustomerPortalAccess(customerId: string): Promise<CustomerPortalAccess[]> {
  return apiFetch(`/customers/${customerId}/portal-access`);
}
export const revokeCustomerPortalAccess = call("DELETE /customers/{customer_id}/portal-access/{access_id}");

type CustomerType = Schema["CustomerCrmResponse"]["customer_type"];

export type PriceClassification = NonNullable<Schema["CustomerCrmCreate"]["price_classification"]>;

export const PRICE_CLASSIFICATIONS: PriceClassification[] = [
  "Stockist",
  "Wholesale",
  "Decorator",
  "Retail",
];

export type CustomerOption = Schema["CustomerOption"];

export type CustomerCrm = Schema["CustomerCrmResponse"];

export type CustomerDuplicateMatch = Schema["CustomerDuplicateMatch"];

export type CreateCustomerPayload = {
  name: string;
  email?: string;
  phone?: string;
  vat_number?: string;
  billing_address?: string;
  customer_type?: CustomerType;
  price_classification?: PriceClassification;
  price_tier?: string;
  credit_limit?: string | null;
  on_hold?: boolean;
  on_hold_reason?: string | null;
  payment_terms_days?: number | null;
  price_list_id?: string | null;
};

export type UpdateCustomerPayload = {
  name?: string;
  email?: string | null;
  phone?: string | null;
  vat_number?: string | null;
  billing_address?: string | null;
  customer_type?: CustomerType;
  price_classification?: PriceClassification;
  price_tier?: string;
  credit_limit?: string | null;
  on_hold?: boolean;
  on_hold_reason?: string | null;
  payment_terms_days?: number | null;
  price_list_id?: string | null;
};

export const listCustomerOptions = (archived: boolean | "all" = false) =>
  call("GET /customers/options", { query: { archived: `${archived}` } })();

export const setCustomerArchived = (id: string, isArchived: boolean) =>
  send("PATCH /customers/{customer_id}/archive")(id, { is_archived: isArchived });

export const findCustomerDuplicates = (query: { name?: string; email?: string; phone?: string }) =>
  call("GET /customers/duplicates", {
    query: { name: query.name?.trim(), email: query.email?.trim(), phone: query.phone?.trim() },
  })();

export const getCustomer = call("GET /customers/{customer_id}");

/** POST /customers ignores the credit fields (CustomerCrmCreate has none); only PATCH applies them. */
function buildCustomerPayload(payload: UpdateCustomerPayload, method: "POST" | "PATCH") {
  /** A blank field is cleared by PATCH and left out by POST; an absent one is always left out. */
  const text = (value: string | null | undefined) =>
    value === undefined ? undefined : value?.trim() || (method === "PATCH" ? null : undefined);
  return {
    name: payload.name?.trim(),
    email: text(payload.email),
    phone: text(payload.phone),
    vat_number: text(payload.vat_number),
    billing_address: text(payload.billing_address),
    credit_limit: text(payload.credit_limit),
    on_hold_reason: text(payload.on_hold_reason),
    customer_type: payload.customer_type || undefined,
    price_classification: payload.price_classification || undefined,
    price_tier: payload.price_tier?.trim() || undefined,
    on_hold: payload.on_hold,
    payment_terms_days: payload.payment_terms_days,
    price_list_id: payload.price_list_id === undefined ? undefined : payload.price_list_id?.trim() || null,
  };
}

export const createCustomer = (payload: CreateCustomerPayload) =>
  send("POST /customers")({ ...buildCustomerPayload(payload, "POST"), name: payload.name.trim() });

export const updateCustomer = (id: string, payload: UpdateCustomerPayload) =>
  send("PATCH /customers/{customer_id}")(id, buildCustomerPayload(payload, "PATCH"));

export const repriceCustomerDrafts = call("POST /customers/{customer_id}/reprice-drafts");

export type DeliveryStatus = Schema["DeliveryStatus"];

export type DeliverySourceType = Schema["DeliverySourceType"];

export type DeliveryListItem = Schema["DeliveryListItem"];

/** A `deliveries` workspace row: closed once delivered or cancelled. */
export type WorkspaceDeliveryRow = Schema["WorkspaceDeliveryRow"];

export type Delivery = Schema["DeliveryResponse"];

export type CreateDeliveryPayload = Schema["DeliveryCreate"];

export type CompleteDeliveryPayload = Schema["DeliveryComplete"];

export const DELIVERY_STATUS_LABELS: Record<DeliveryStatus, string> = {
  draft: "Draft",
  packed: "Packed",
  loaded: "Loaded",
  delivered: "Delivered",
  cancelled: "Cancelled",
};

export const listDeliveries = (params?: ListParams & { line_sku_id?: string; line_description?: string }) =>
  apiFetch<Page<DeliveryListItem>>(`/deliveries${queryString({
    ...listQuery(params),
    line_sku_id: params?.line_sku_id,
    line_description: params?.line_description,
  })}`);

export const getDelivery = call("GET /deliveries/{delivery_id}");

export const createDelivery = (payload: CreateDeliveryPayload) =>
  send("POST /deliveries")({
    source_type: payload.source_type,
    location_id: payload.location_id,
    invoice_id: (payload.source_type === "invoice" && payload.invoice_id) || undefined,
    layby_id: (payload.source_type === "layby" && payload.layby_id) || undefined,
    sales_order_id: (payload.source_type === "sales_order" && payload.sales_order_id) || undefined,
    notes: payload.notes?.trim() || undefined,
  });

export const packDelivery = (id: string, cartonCount?: number) =>
  send("POST /deliveries/{delivery_id}/pack")(id, { carton_count: cartonCount ?? undefined });

export const loadDelivery = call("POST /deliveries/{delivery_id}/load");

export const updateDeliveryTracking = (id: string, payload: { tracking_number?: string; carrier?: string }) =>
  send("PATCH /deliveries/{delivery_id}/tracking")(id, payload);

export const completeDelivery = (id: string, payload?: CompleteDeliveryPayload) =>
  send("POST /deliveries/{delivery_id}/complete")(id, {
    delivery_date: payload?.delivery_date?.trim() || undefined,
    tracking_number: payload?.tracking_number || undefined,
    carrier: payload?.carrier || undefined,
  });

export const cancelDelivery = call("POST /deliveries/{delivery_id}/cancel");

export function isInvoiceFullyPaid(invoice: InvoiceListItem): boolean {
  return invoice.payment_status === "paid";
}

export type ReorderRow = Schema["ReorderItemResponse"];
export type ReorderFactoryUnitAmount = Schema["ReorderFactoryUnitAmount"];

export type CreateReorderDraftPoResponse = Omit<Schema["ReorderDraftPoResponse"], "purchase_orders"> & {
  purchase_orders: PurchaseOrderListItem[];
};

export const listReorder = call("GET /reorder");

export const createReorderDraftPo = (
  skuIds: string[],
  factoryUnitAmounts: Record<string, ReorderFactoryUnitAmount>,
) =>
  apiFetch<CreateReorderDraftPoResponse>("/reorder/draft-po", {
    method: "POST",
    body: JSON.stringify({ sku_ids: skuIds, factory_unit_amounts: factoryUnitAmounts }),
  });

// --- Imported records (Cin7): party detail, supplier prices, history, stock by bin ---

export type PartyAddress = Schema["AddressResponse"];

export type PartyContact = Schema["ContactResponse"];

export type PartyKind = "customers" | "suppliers";

export function listPartyAddresses(kind: PartyKind, id: string): Promise<PartyAddress[]> {
  return apiFetch<PartyAddress[]>(`/${kind}/${id}/addresses`);
}

export function listPartyContacts(kind: PartyKind, id: string): Promise<PartyContact[]> {
  return apiFetch<PartyContact[]>(`/${kind}/${id}/contacts`);
}

export type SupplierPriceRow = Schema["SupplierPriceRow"];

export type SalesHistoryRow = Schema["SalesHistoryRow"];

export type PurchaseHistoryRow = Schema["PurchaseHistoryRow"];

export type StockByBinRow = Schema["StockByBinRow"];

export const listSupplierPrices = (params?: ListParams, filters?: { supplier_id?: string; sku_id?: string }) =>
  call("GET /supplier-prices", { query: { ...listQuery(params), ...filters } })();

export const listSalesHistory = (
  params?: ListParams,
  filters?: { customer_id?: string; sku_id?: string; from?: string; to?: string },
) => call("GET /history/sales", { query: { ...listQuery(params), ...filters } })();

export const listPurchaseHistory = (
  params?: ListParams,
  filters?: { supplier_id?: string; from?: string; to?: string },
) => call("GET /history/purchases", { query: { ...listQuery(params), ...filters } })();

export const getSupplier = call("GET /suppliers/{supplier_id}");
