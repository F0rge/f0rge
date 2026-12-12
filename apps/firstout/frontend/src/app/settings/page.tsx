"use client";

import { StaffImage } from "@/components/staff-image";

import {
  Button,
  FileUploaderDropContainer,
  InlineNotification,
  NumberInput,
  Select,
  SelectItem,
  Stack,
  Tab,
  TabList,
  TabPanel,
  TabPanels,
  Tabs,
  TextArea,
  TextInput,
  Tile,
  Toggle,
} from "@carbon/react";
import { ChevronDown, ChevronUp, Close } from "@carbon/icons-react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Suspense, useLayoutEffect, useState } from "react";
import { useSearchParams } from "next/navigation";

import {
  ApiError,
  canMutateSettings,
  isActiveLocation,
  settingsLogoUrl,
  updateSettings,
  uploadCompanyLogo,
  type AppSettings,
  type DocumentSequence,
  type Location,
} from "@/lib/api";
import { LabelSettings } from "@/app/settings/label-settings";
import { DocumentTemplateSettings } from "@/app/settings/document-template";
import { useAuth } from "@/lib/auth";
import { currentForWrite, isAccessDenied } from "@/lib/query-client";
import { queryKeys, referenceQueries } from "@/lib/queries";
import { AdminDirectoryLinks, AdminPageHeader } from "@/components/administration";
import { PageLoading } from "@/components/page-loading";
import { ADMIN_DESTINATIONS, SETTINGS_SECTIONS, findSettingsSection, type SettingsSection } from "@/lib/admin-navigation";
import { AdminSaveActions, confirmDiscardChanges } from "@/components/admin-save-actions";
import { changedSettingsFields, useSettingsDrafts, type SettingsDraft } from "@/components/settings-drafts";
import { SettingsPanelLoading } from "./loading-layout";
import styles from "./settings.module.css";

const DOC_TYPE_LABELS: Record<string, string> = {
  invoice: "Invoice",
  credit_note: "Credit note",
  bill: "Bill",
  payment: "Payment",
  purchase_order: "Purchase order",
  delivery: "Delivery",
  stock_return: "Return",
  journal: "Journal",
  layby: "Layby",
  transfer: "Transfer",
  pick: "Pick",
  quote: "Quote",
  sales_order: "Sales order",
};

function docTypeLabel(docType: string): string {
  return DOC_TYPE_LABELS[docType] ?? docType;
}

function SettingsForm({ section }: { section: SettingsSection }) {
  const { user } = useAuth();
  const settings = useQuery({ ...referenceQueries.settings, enabled: !!user });
  const needsLocations = section === "locations";
  const locations = useQuery({ ...referenceQueries.locations, enabled: !!user && needsLocations });
  const reads = needsLocations ? [settings, locations] : [settings];
  const failed = reads.filter((query) => query.isError);
  const denied = failed.some((query) => isAccessDenied(query.error));
  const drafts = useSettingsDrafts();
  useLayoutEffect(() => {
    if (isAccessDenied(settings.error)) {
      for (const { id } of SETTINGS_SECTIONS) drafts.set(id);
    } else if (needsLocations && isAccessDenied(locations.error)) {
      drafts.set("locations");
    }
  }, [drafts, settings.error, locations.error, needsLocations]);
  const panel = SETTINGS_SECTIONS.find((item) => item.id === section)!;
  const canMutate = canMutateSettings(user);
  const current = reads.every(currentForWrite);
  if (!user) return null;
  return (
    <Stack gap={5}>
      {failed.length > 0 && <>
        <InlineNotification kind="error" title="Could not load settings" subtitle={failed[0].error?.message} hideCloseButton lowContrast />
        <Button kind="secondary" onClick={() => failed.forEach((query) => { void query.refetch(); })}>Try again</Button>
      </>}
      {!denied && (settings.data ? (
        <Tile className={styles.panel}>
          {section === "labels"
            ? <LabelSettings key={String(canMutate)} settings={settings.data} canMutate={canMutate} current={current} />
            : <SettingsEditor key={String(canMutate)} section={section} settings={settings.data}
                locations={(locations.data ?? []).filter(isActiveLocation)} canMutate={canMutate} current={current} />}
        </Tile>
      ) : settings.isPending ? <Tile className={styles.panel}><SettingsPanelLoading panel={panel.label} /></Tile> : null)}
    </Stack>
  );
}

function SettingsEditor({ section, settings, locations, canMutate, current }: {
  section: SettingsSection;
  settings: AppSettings;
  locations: Location[];
  canMutate: boolean;
  current: boolean;
}) {
  const drafts = useSettingsDrafts();
  const client = useQueryClient();
  const [draft, setDraft] = useState<SettingsDraft>(() => (canMutate && drafts.get(section)) || { fields: {} });
  const fields = { ...settings, ...draft.fields };
  const pickPriority = fields.pick_priority;
  const [holdInput, setHoldInput] = useState<string>();
  const tillHoldHours = holdInput ?? String(fields.till_hold_hours);
  const holdHours = Number(tillHoldHours);
  const holdHoursValid = Number.isInteger(holdHours) && holdHours >= 1 && holdHours <= 24;
  const [selectedDocumentType, setSelectedDocumentType] = useState(draft.sequence?.doc_type ?? "invoice");
  const documentSequences = settings.document_sequences;
  const savedSequence = documentSequences.find((row) => row.doc_type === selectedDocumentType) ?? documentSequences[0];
  const activeSequence = savedSequence && draft.sequence?.doc_type === savedSequence.doc_type
    ? { ...savedSequence, ...draft.sequence } : savedSequence;
  const [addLocationId, setAddLocationId] = useState("");
  const [logoUploading, setLogoUploading] = useState(false);
  const [logoVersion, setLogoVersion] = useState(0);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const warehouses = locations.filter((location) => location.type === "warehouse");
  const showrooms = locations.filter((location) => location.type === "showroom");

  function edit(patch: Partial<AppSettings>) {
    setDraft((previous) => ({
      ...previous, fields: changedSettingsFields(settings, { ...previous.fields, ...patch }),
    }));
  }
  const dirty = Object.keys(draft.fields).length > 0 || !!draft.sequence;
  useLayoutEffect(() => {
    drafts.set(section, canMutate && dirty ? draft : undefined);
  }, [drafts, section, canMutate, dirty, draft]);

  async function handleSave() {
    if (!current || !canMutate || saving || logoUploading || !dirty || (section === "locations" && !holdHoursValid)) return;
    const submittedDraft = drafts.get(section);
    setSaving(true);
    setError(null);
    setNotice(null);
    try {
      const { vat_percent, ...editedFields } = draft.fields;
      const patch: Parameters<typeof updateSettings>[0] = { ...editedFields };
      for (const key of ["legal_name", "address", "vat_number"] as const) {
        if (typeof patch[key] === "string") patch[key] = patch[key].trim();
      }
      for (const key of ["trading_name", "cipc_number", "bank_name", "bank_account", "bank_branch_code",
        "max_till_discount_percent", "po_approval_threshold_zar"] as const) {
        if (typeof patch[key] === "string") patch[key] = patch[key].trim() || null;
      }
      if (vat_percent !== undefined) patch.vat_rate = (Number(vat_percent) / 100).toFixed(4);
      if (draft.sequence) patch.document_sequences = [draft.sequence];
      const updated = await updateSettings(patch);
      if (drafts.get(section) === submittedDraft) drafts.set(section);
      setDraft({ fields: {} });
      setHoldInput(undefined);
      client.setQueryData(queryKeys.settings, updated);
      setNotice(updated.warning ?? "Settings saved.");
    } catch (err: unknown) {
      setError(
        err instanceof ApiError ? err.message : "Failed to save settings",
      );
    } finally {
      setSaving(false);
    }
  }

  async function handleLogoUpload(file: File) {
    if (!current || !canMutate || saving || logoUploading) return;
    setLogoUploading(true);
    setError(null);
    setNotice(null);
    try {
      const updated = await uploadCompanyLogo(file);
      client.setQueryData(queryKeys.settings, updated);
      setLogoVersion((version) => version + 1);
      setNotice("Company logo uploaded.");
    } catch (err: unknown) {
      setError(err instanceof ApiError ? err.message : "Failed to upload logo");
    } finally {
      setLogoUploading(false);
    }
  }

  function updateSequence(
    docType: string,
    patch: Partial<Pick<DocumentSequence, "prefix" | "padding">>,
  ) {
    if (!activeSequence || !savedSequence) return;
    const changes = changedSettingsFields(savedSequence, { ...draft.sequence, ...patch });
    const sequence = Object.keys(changes).length ? { doc_type: docType, ...changes } : undefined;
    setDraft((previous) => ({ ...previous, sequence }));
  }

  const pickPrioritySection = (
    <Stack gap={3}>
      <p className="cds--label">Pick priority</p>
      <p className="firstout-muted-text">
        Ordered location list for kit picks. Empty derives order by location
        type.
      </p>
      {pickPriority.length === 0 ? (
        <p className="cds--type-body-01">No priority set — derive by type.</p>
      ) : (
        pickPriority.map((locationId, index) => {
          const location = locations.find((entry) => entry.id === locationId);
          return (
            <div key={locationId} className="firstout-pick-priority-row">
              <span>
                {index + 1}. {location?.name ?? locationId}
              </span>
              <div className="firstout-catalogue-actions">
                <Button
                  kind="ghost"
                  size="sm"
                  hasIconOnly
                  renderIcon={ChevronUp}
                  iconDescription="Move up"
                  disabled={!canMutate || saving || index === 0}
                  onClick={() => {
                    const next = [...pickPriority];
                    const swap = next[index - 1];
                    next[index - 1] = next[index];
                    next[index] = swap;
                    edit({ pick_priority: next });
                  }}
                />
                <Button
                  kind="ghost"
                  size="sm"
                  hasIconOnly
                  renderIcon={ChevronDown}
                  iconDescription="Move down"
                  disabled={
                    !canMutate || saving || index === pickPriority.length - 1
                  }
                  onClick={() => {
                    const next = [...pickPriority];
                    const swap = next[index + 1];
                    next[index + 1] = next[index];
                    next[index] = swap;
                    edit({ pick_priority: next });
                  }}
                />
                <Button
                  kind="ghost"
                  size="sm"
                  hasIconOnly
                  renderIcon={Close}
                  iconDescription="Remove"
                  disabled={!canMutate || saving}
                  onClick={() =>
                    edit({ pick_priority: pickPriority.filter((id) => id !== locationId) })
                  }
                />
              </div>
            </div>
          );
        })
      )}
      <Select
        id="add-pick-priority"
        labelText="Add location"
        value={addLocationId}
        disabled={!canMutate || saving}
        onChange={(event) => {
          const nextId = event.target.value;
          if (!nextId) {
            return;
          }
          if (!pickPriority.includes(nextId)) edit({ pick_priority: [...pickPriority, nextId] });
          setAddLocationId("");
        }}
      >
        <SelectItem value="" text="Select location" />
        {locations
          .filter((location) => !pickPriority.includes(location.id))
          .map((location) => (
            <SelectItem
              key={location.id}
              value={location.id}
              text={location.name}
            />
          ))}
      </Select>
    </Stack>
  );

  function discardChanges() {
    if (saving || logoUploading) return;
    drafts.set(section);
    setDraft({ fields: {} });
    setHoldInput(undefined);
    setAddLocationId("");
    setError(null);
    setNotice(null);
  }

  return (
    <Stack gap={5}>
      {error ? <InlineNotification kind="error" title="Settings" subtitle={error} hideCloseButton lowContrast /> : null}
      {notice || settings?.warning ? (
        <InlineNotification
          kind={settings?.warning ? "warning" : "success"}
          title={settings?.warning ? "Non-default settings" : "Settings"}
          subtitle={notice ?? settings?.warning ?? undefined}
          hideCloseButton
          lowContrast
        />
      ) : null}
      {section === "company" ? (
        <>
          <div className={styles.formGrid}>
            <TextInput
              id="legal-name"
              labelText="Legal name"
              value={fields.legal_name}
              disabled={!canMutate || saving}
              onChange={(event) => edit({ legal_name: event.target.value })}
            />
            <TextInput
              id="trading-name"
              labelText="Trading name"
              helperText="Optional — shown on documents when set."
              value={fields.trading_name ?? ""}
              disabled={!canMutate || saving}
              onChange={(event) =>
                edit({ trading_name: event.target.value || null })
              }
            />
          </div>
          <TextArea
            id="company-address"
            labelText="Address"
            value={fields.address}
            disabled={!canMutate || saving}
            onChange={(event) => edit({ address: event.target.value })}
          />
          <div className={styles.formGrid}>
            <TextInput
              id="company-vat-number"
              labelText="VAT number"
              value={fields.vat_number}
              disabled={!canMutate || saving}
              onChange={(event) => edit({ vat_number: event.target.value })}
            />
            <TextInput
              id="cipc-number"
              labelText="CIPC number"
              helperText="Optional company registration number."
              value={fields.cipc_number ?? ""}
              disabled={!canMutate || saving}
              onChange={(event) =>
                edit({ cipc_number: event.target.value || null })
              }
            />
            <TextInput
              id="bank-name"
              labelText="Bank name"
              value={fields.bank_name ?? ""}
              disabled={!canMutate || saving}
              onChange={(event) => edit({ bank_name: event.target.value || null })}
            />
            <TextInput
              id="bank-account"
              labelText="Bank account"
              value={fields.bank_account ?? ""}
              disabled={!canMutate || saving}
              onChange={(event) =>
                edit({ bank_account: event.target.value || null })
              }
            />
            <TextInput
              id="bank-branch-code"
              labelText="Branch code"
              value={fields.bank_branch_code ?? ""}
              disabled={!canMutate || saving}
              onChange={(event) =>
                edit({ bank_branch_code: event.target.value || null })
              }
            />
          </div>
          <div>
            <p className="cds--type-label-01">Company logo</p>
            <p className="firstout-muted-text cds--type-helper-text-01">
              JPEG or PNG. Shown on tax invoices and till receipts.
              Upload replaces any existing logo.
            </p>
            {settings.has_logo ? (
              <StaffImage
                className="firstout-company-logo"
                src={`${settingsLogoUrl()}?v=${logoVersion}`}
                alt="Company logo"
              />
            ) : null}
            {canMutate ? (
              <FileUploaderDropContainer
                accept={["image/jpeg", "image/png"]}
                labelText={
                  logoUploading
                    ? "Uploading logo…"
                    : "Drag and drop a logo here or click to upload"
                }
                multiple={false}
                disabled={!current || saving || logoUploading}
                onAddFiles={(_event, { addedFiles }) => {
                  const file = addedFiles[0];
                  if (file) {
                    void handleLogoUpload(file);
                  }
                }}
              />
            ) : null}
          </div>
          <Select id="financial-year" labelText="Financial year starts in" disabled={!canMutate || saving}
            value={fields.financial_year_start_month} onChange={(event) => edit({financial_year_start_month: Number(event.target.value)})}>
            {Array.from({length:12},(_,i)=><SelectItem key={i} value={i+1} text={new Date(2026,i,1).toLocaleString("en-GB",{month:"long"})}/>)}
          </Select>
          <NumberInput
            id="vat-percent"
            label="VAT rate (%)"
            helperText="Changes apply to new documents; existing documents keep the rate they were priced at."
            value={fields.vat_percent}
            min={0}
            max={100}
            step={0.01}
            disabled={!canMutate || saving}
            onChange={(_, { value }) => {
              if (
                typeof value === "number" ||
                typeof value === "string"
              ) {
                edit({ vat_percent: String(value) });
              }
            }}
          />
          <TextInput
            id="home-currency"
            labelText="Home currency"
            helperText="Locked default is ZAR."
            value={fields.home_currency}
            maxLength={3}
            disabled={!canMutate || saving}
            onChange={(event) =>
              edit({ home_currency: event.target.value.toUpperCase() })
            }
          />
        </>
      ) : null}
      {section === "documents" ? (
        <>
          <Select
            id="document-type"
            labelText="Document type"
            value={activeSequence?.doc_type ?? ""}
            onChange={(event) => {
              if (!confirmDiscardChanges(dirty)) return;
              discardChanges();
              setSelectedDocumentType(event.target.value);
            }}
            disabled={saving || documentSequences.length === 0}
          >
            {documentSequences.length === 0 ? <SelectItem value="" text="No document sequences" /> : null}
            {documentSequences.map((row) => (
              <SelectItem key={row.doc_type} value={row.doc_type} text={docTypeLabel(row.doc_type)} />
            ))}
          </Select>
          {activeSequence ? (
            <div className={styles.formGrid}>
              <TextInput
                id="sequence-prefix"
                labelText="Prefix"
                value={activeSequence.prefix}
                maxLength={8}
                disabled={!canMutate || saving}
                onChange={(event) => updateSequence(activeSequence.doc_type, { prefix: event.target.value })}
              />
              <NumberInput
                id="sequence-padding"
                label="Padding"
                min={1}
                max={12}
                step={1}
                value={activeSequence.padding}
                disabled={!canMutate || saving}
                onChange={(_, { value }) => {
                  if (typeof value === "number") updateSequence(activeSequence.doc_type, { padding: value });
                }}
              />
              <TextInput id="sequence-next" labelText="Next value" value={String(activeSequence.next_value)} readOnly />
            </div>
          ) : null}
          <p className="cds--type-helper-text-01">Prefix and padding apply to new documents. Cancelled documents keep their numbers.</p>
        </>
      ) : null}
      {section === "locations" ? (
        <>
          <Select
            id="default-receive-location"
            labelText="Default receive location"
            helperText="Warehouse locations only."
            value={fields.default_receive_location_id ?? ""}
            disabled={!canMutate || saving}
            onChange={(event) =>
              edit({ default_receive_location_id: event.target.value || null })
            }
          >
            <SelectItem value="" text="None" />
            {warehouses.map((location) => (
              <SelectItem
                key={location.id}
                value={location.id}
                text={location.name}
              />
            ))}
          </Select>
          <div className={styles.formGrid}>
            <Select
              id="default-till-location"
              labelText="Default till location"
              helperText="Showroom locations only."
              value={fields.default_till_location_id ?? ""}
              disabled={!canMutate || saving}
              onChange={(event) =>
                edit({ default_till_location_id: event.target.value || null })
              }
            >
              <SelectItem value="" text="None" />
              {showrooms.map((location) => (
                <SelectItem
                  key={location.id}
                  value={location.id}
                  text={location.name}
                />
              ))}
            </Select>
            <NumberInput
              id="till-hold-hours"
              allowEmpty
              label="Sale hold time (hours)"
              helperText="Applies to every till. An open sale expires this long after its last change; a held sale this long after it was held or resumed. Expiry deletes the sale and releases its reserved stock."
              invalid={!holdHoursValid}
              invalidText="Enter a whole number of hours from 1 to 24."
              value={tillHoldHours}
              min={1}
              max={24}
              step={1}
              disabled={!canMutate || saving}
              onChange={(_, { value }) => {
                if (typeof value === "number" || typeof value === "string") {
                  setHoldInput(String(value));
                  edit({ till_hold_hours: Number(value) });
                }
              }}
            />
          </div>
          <Toggle
            id="always-prefer-warehouse"
            labelText="Always prefer warehouse"
            labelA="Off"
            labelB="On"
            toggled={fields.always_prefer_warehouse}
            onToggle={(checked) => edit({ always_prefer_warehouse: checked })}
            disabled={!canMutate || saving}
          />
          {pickPrioritySection}
        </>
      ) : null}
      {section === "operations" ? (
        <>
          <NumberInput
            id="payment-terms-days"
            label="Default payment terms (days)"
            helperText="Used for new invoices when a customer has no override."
            value={fields.payment_terms_days}
            min={0}
            max={365}
            step={1}
            disabled={!canMutate || saving}
            onChange={(_, { value }) => {
              if (typeof value === "number") {
                edit({ payment_terms_days: value });
              }
            }}
          />
          <NumberInput
            id="max-till-discount-percent"
            allowEmpty
            label="Max till discount (%)"
            helperText="Empty = no cap. 0 is a valid cap."
            value={fields.max_till_discount_percent ?? ""}
            min={0}
            max={100}
            step={0.01}
            disabled={!canMutate || saving}
            onChange={(_, { value }) => {
              if (
                typeof value === "number" ||
                typeof value === "string"
              ) {
                edit({ max_till_discount_percent: String(value) || null });
              }
            }}
          />
          <NumberInput
            id="po-approval-threshold-zar"
            allowEmpty
            label="PO approval threshold (ZAR)"
            helperText="Empty = no cap. POs above this need users.manage to create."
            value={fields.po_approval_threshold_zar ?? ""}
            min={0}
            step={0.01}
            disabled={!canMutate || saving}
            onChange={(_, { value }) => {
              if (
                typeof value === "number" ||
                typeof value === "string"
              ) {
                edit({ po_approval_threshold_zar: String(value) || null });
              }
            }}
          />
          <p className="cds--type-body-01">
            Clerk manages sign-in session duration and security.
          </p>
        </>
      ) : null}
      <AdminSaveActions canMutate={canMutate} saving={saving || logoUploading} dirty={dirty} saveDisabled={!current || (section === "locations" && !holdHoursValid)} onDiscard={discardChanges} onSave={() => void handleSave()} />
    </Stack>
  );
}

/** Design (the printed layout) first; Numbering is the sequence form as it was. */
function DocumentSettings() {
  const { user } = useAuth();
  return (
    <Tabs>
      <TabList aria-label="Document settings">
        <Tab>Design</Tab>
        <Tab>Numbering</Tab>
      </TabList>
      <TabPanels>
        <TabPanel className={styles.tabPanel}>
          <DocumentTemplateSettings canMutate={canMutateSettings(user)} />
        </TabPanel>
        <TabPanel className={styles.tabPanel}>
          <SettingsForm section="documents" />
        </TabPanel>
      </TabPanels>
    </Tabs>
  );
}

function SettingsContent() {
  const section = findSettingsSection(useSearchParams().get("tab"));
  if (section) {
    return (
      <Stack gap={6}>
        <AdminPageHeader title={section.label} description={section.description} />
        {section.id === "documents" ? <DocumentSettings /> : <SettingsForm key={section.id} section={section.id} />}
      </Stack>
    );
  }

  const { label, description } = ADMIN_DESTINATIONS.settings;
  return (
    <Stack gap={6}>
      <AdminPageHeader title={label} description={description} />
      {(["Business", "Operations"] as const).map((group) => (
        <Stack key={group} gap={4}>
          <h2 className="cds--type-heading-03">{group}</h2>
          <AdminDirectoryLinks items={[...(group === "Operations" ? ["locationsPage" as const] : []), ...SETTINGS_SECTIONS.filter((entry) => entry.group === group).map(({ id }) => id)]} />
        </Stack>
      ))}
      <Stack gap={4}>
        <h2 className="cds--type-heading-03">Catalogue lists</h2>
        <AdminDirectoryLinks items={["categories", "materials"]} />
      </Stack>
      <Stack gap={4}>
        <h2 className="cds--type-heading-03">Integrations</h2>
        <AdminDirectoryLinks items={["integrations"]} />
      </Stack>
    </Stack>
  );
}

export default function SettingsPage() {
  return (
    <Suspense fallback={<PageLoading kind="status" label="Loading settings…" />}>
      <SettingsContent />
    </Suspense>
  );
}
