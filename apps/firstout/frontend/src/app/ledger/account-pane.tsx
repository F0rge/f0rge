import { Button, Tag, Tabs, Tab, TabList, TabPanels, TabPanel } from "@carbon/react";
import { RecordDetails, RecordDetail } from "@/components/record-workspace";
import { canMutateBooks, taxTreatmentLabel, updateAccount } from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { useActionConfirmation } from "@/hooks/use-action-confirmation";
import { formatZarCents as money } from "@/lib/money";
import { formatDateTime } from "@/lib/dates";
import { naturalBalance } from "@/lib/books-maths";
import { ErrorNotice } from "@/components/error-notice";
import type { Period, LedgerAccount } from "../books/period-bar";
import { AccountTransactions } from "./account-transactions";
import { Natural } from "./natural";

/** Movement on the account's own side: up is plus, down is minus. */
const signed = (n: string) => (Number(n) > 0 ? money(n).replace("R ", "R +") : money(n));
import { useJournalActions } from "./journals-table";

export function AccountPane({
  p,
  account: a,
  onEdit,
  onChanged,
}: {
  p: Period;
  account: LedgerAccount;
  onEdit: () => void;
  onChanged: () => Promise<unknown>;
}) {
  const { user } = useAuth();
  const { confirm, confirmation } = useActionConfirmation();
  const journals = useJournalActions(p);
  const hidden = a.closing === null;
  const action = a.is_archived ? "Restore" : "Archive";
  const history = a.month_ends.map((n) => Number(naturalBalance(n, a.type).amount)),
    hi = Math.max(...history),
    lo = Math.min(...history);
  return (
    <section className="book-card book-stack">
      {confirmation}
      {journals.panel}
      <ErrorNotice error={journals.error} onClose={() => journals.setError(null)} />
      <div className="book-between">
        <h2>
          {a.code} {a.name}
        </h2>
        <Button kind="ghost" size="sm" href={p.href("/ledger")}>
          All journals
        </Button>
      </div>
      <div>
        <Tag>{a.type}</Tag>
        {a.is_system && <Tag type="outline">System account</Tag>} {taxTreatmentLabel(a.tax_treatment)}
      </div>
      {hidden ? (
        <p>Stock cost access is required to see these balances.</p>
      ) : (
        <>
          <div className="book-figures">
            <div>
              Opening balance
              <strong>
                <Natural value={a.opening ?? 0} type={a.type} />
              </strong>
            </div>
            <div>
              Movement
              <strong>{signed(naturalBalance(a.movement ?? 0, a.type).amount)}</strong>
            </div>
            <div>
              Closing balance
              <strong>
                <Natural value={a.closing ?? 0} type={a.type} />
              </strong>
            </div>
          </div>
          <div className="book-between">
            <span>Month-end balance · last 12 months</span>
            <svg
              width="176"
              height="44"
              role="img"
              aria-label={"Balances by month, oldest first: " + history.map((n) => money(n)).join(", ")}
            >
              <polyline
                fill="none"
                stroke="#6929c4"
                strokeWidth="2"
                points={history
                  .map((n, i) => [i * 15 + 4, 38 - (32 * (n - lo)) / (hi - lo || 1)].join(","))
                  .join(" ")}
              />
            </svg>
          </div>
        </>
      )}
      <Tabs key={a.id}>
        <TabList aria-label="Account sections">
          {hidden ? null : <Tab>Transactions</Tab>}
          <Tab>About this account</Tab>
          <Tab>History</Tab>
        </TabList>
        <TabPanels>
          {hidden ? null : (
            <TabPanel>
              <AccountTransactions
                p={p}
                account={a}
                activeId={journals.record ?? p.search.get("entry")}
                view={journals.view}
              />
            </TabPanel>
          )}
          <TabPanel>
            <div className="book-stack">
              <RecordDetails>
                <RecordDetail label="Code">{a.code}</RecordDetail>
                <RecordDetail label="Type">{a.type}</RecordDetail>
                <RecordDetail label="Tax treatment">{taxTreatmentLabel(a.tax_treatment)}</RecordDetail>
                <RecordDetail label="Status">{a.is_archived ? "Archived" : "Active"}</RecordDetail>
                <RecordDetail label="Bank account">{a.is_bank ? "Yes" : "No"}</RecordDetail>
                <RecordDetail label="Protection">
                  {a.is_system ? "System account — protected" : "Custom account"}
                </RecordDetail>
              </RecordDetails>
              <p>Posted balances and journal history remain linked when an account is archived.</p>
              {canMutateBooks(user) && !a.is_system && (
                <div className="book-row">
                  <Button kind="tertiary" onClick={onEdit}>
                    Edit account
                  </Button>
                  <Button
                    kind="ghost"
                    onClick={(e) =>
                      confirm(e.currentTarget, {
                        heading: action + " " + a.code + " " + a.name + "?",
                        description: a.is_archived
                          ? "Allow posting to this account again."
                          : "Stop new postings. Existing entries stay on record.",
                        primaryText: action,
                        onSubmit: async () => {
                          await updateAccount(a.id, { is_archived: !a.is_archived });
                          await onChanged();
                        },
                      })
                    }
                  >
                    {action}
                  </Button>
                </div>
              )}
            </div>
          </TabPanel>
          <TabPanel>
            <p>Created {formatDateTime(a.created_at)}</p>
            <p>Last updated {formatDateTime(a.updated_at)}</p>
          </TabPanel>
        </TabPanels>
      </Tabs>
    </section>
  );
}
