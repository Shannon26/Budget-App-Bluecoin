import { useCallback, useEffect, useRef, useState } from "react";
import {
  api,
  ApiError,
  onUnauthorized,
  setMemberSession,
  type MemberSession,
} from "./shared/api";
import { localDateValue } from "./shared/date";
import { MemberContext } from "./shared/MemberContext";
import ProfileModal from "./shared/ProfileModal";
import type { BudgetState, Member } from "./shared/types";
import CommandCenter, { type CommandScreen } from "./features/command-center/CommandCenter";
import BalanceSheet from "./features/reports/BalanceSheet";
import CashFlowTrend from "./features/reports/CashFlowTrend";
import CreditCardSummary from "./features/reports/CreditCardSummary";
import Budgets from "./features/budgets/Budgets";
import CategoryManager from "./features/categories/CategoryManager";
import LabelsManager from "./features/labels/LabelsManager";
import Ledger from "./features/ledger/Ledger";
import Overview from "./features/overview/Overview";
import ItemsSummary from "./features/reports/ItemsSummary";
import LabelReport from "./features/reports/LabelReport";
import NetEarnings from "./features/reports/NetEarnings";
import { useOverviewForms } from "./features/overview/useOverviewForms";

const MEMBER_ID_KEY = "paisa.memberId";
const MEMBER_TOKEN_KEY = "paisa.memberToken";

function readStoredSession(): MemberSession | null {
  try {
    const rawId = localStorage.getItem(MEMBER_ID_KEY);
    const token = localStorage.getItem(MEMBER_TOKEN_KEY);
    const memberId = rawId === null ? NaN : Number(rawId);
    if (!Number.isSafeInteger(memberId) || memberId <= 0 || !token) return null;
    return { memberId, token };
  } catch {
    return null;
  }
}

function clearStoredSession(): void {
  try {
    localStorage.removeItem(MEMBER_ID_KEY);
    localStorage.removeItem(MEMBER_TOKEN_KEY);
  } catch {
    // Server-driven sign-in still works when browser storage is unavailable.
  }
}

function storeSession(session: MemberSession): void {
  try {
    localStorage.setItem(MEMBER_ID_KEY, String(session.memberId));
    localStorage.setItem(MEMBER_TOKEN_KEY, session.token);
  } catch {
    // The active in-memory session remains usable when browser storage is unavailable.
  }
}

const emptyState: BudgetState = {
  current_member: { id: 0, name: "", is_designated: false },
  household_enabled: false,
  pending_incoming_requests: 0,
  accounts: [],
  account_types: [],
  totals: { income_minor: 0, expense_minor: 0 },
  categories: [],
  category_totals: [],
  saved_filters: [],
  labels: [],
  entries: [],
};

type Tab = CommandScreen | "overview" | "ledger" | "categories" | "labels" | "budgets" | "reports" | "items" | "label-report" | "balance" | "cards" | "cash-flow";

function batchIdFromUrl(): string | null {
  const value = new URLSearchParams(window.location.search).get("batch_id");
  return value?.trim() ? value : null;
}

export default function App() {
  const [initialBatchId] = useState(batchIdFromUrl);
  const [data, setData] = useState<BudgetState>(emptyState);
  const [activeTab, setActiveTab] = useState<Tab>(initialBatchId ? "ledger" : "command-center");
  const [historyAccountId, setHistoryAccountId] = useState<number | null>(null);
  const [ledgerBatchId, setLedgerBatchId] = useState<string | null>(initialBatchId);
  const [budgetMonth, setBudgetMonth] = useState(() => localDateValue().slice(0, 7));
  const [invalidDateCorrection, setInvalidDateCorrection] = useState(false);
  const [loading, setLoading] = useState(true);
  const [booting, setBooting] = useState(true);
  const [householdEnabled, setHouseholdEnabled] = useState(false);
  const householdEnabledRef = useRef(false);
  const [currentMember, setCurrentMember] = useState<Member | null>(null);
  const [pendingIncomingRequests, setPendingIncomingRequests] = useState(0);
  const [profileModal, setProfileModal] = useState<"sign-in" | "switch" | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const generationRef = useRef(0);
  const mountedRef = useRef(true);

  useEffect(() => {
    const url = new URL(window.location.href);
    if (activeTab === "ledger" && ledgerBatchId) url.searchParams.set("batch_id", ledgerBatchId);
    else url.searchParams.delete("batch_id");
    window.history.replaceState(null, "", url);
  }, [activeTab, ledgerBatchId]);

  const onMessage = useCallback((message: string, isError = false) => {
    if (isError) {
      setError(message);
      setNotice(null);
    } else {
      setNotice(message);
      setError(null);
    }
  }, []);

  const requireSignIn = useCallback(() => {
    generationRef.current += 1;
    setMemberSession(null);
    clearStoredSession();
    setData(emptyState);
    setCurrentMember(null);
    setPendingIncomingRequests(0);
    setLoading(false);
    setError(null);
    setNotice(null);
    setProfileModal("sign-in");
  }, []);

  const loadState = useCallback(
    async (generation: number) => {
      setLoading(true);
      try {
        const next = await api.state();
        if (!mountedRef.current || generation !== generationRef.current) return;
        setData(next);
        setCurrentMember(next.current_member);
        setPendingIncomingRequests(next.pending_incoming_requests);
        setHouseholdEnabled(next.household_enabled);
        householdEnabledRef.current = next.household_enabled;
        setError(null);
      } catch (reason) {
        if (!mountedRef.current || generation !== generationRef.current) return;
        if (reason instanceof ApiError && reason.status === 401 && householdEnabledRef.current) {
          requireSignIn();
          return;
        }
        setError(reason instanceof Error ? reason.message : "Could not load your ledger");
      } finally {
        if (mountedRef.current && generation === generationRef.current) setLoading(false);
      }
    },
    [requireSignIn],
  );

  const refresh = useCallback(
    () => loadState(generationRef.current),
    [loadState],
  );

  useEffect(() => {
    mountedRef.current = true;
    onUnauthorized(() => {
      if (householdEnabledRef.current) requireSignIn();
    });
    return () => {
      mountedRef.current = false;
      onUnauthorized(null);
    };
  }, [requireSignIn]);

  useEffect(() => {
    let current = true;
    setMemberSession(null);
    void (async () => {
      try {
        const health = await api.health();
        if (!current) return;
        setHouseholdEnabled(health.household_enabled);
        householdEnabledRef.current = health.household_enabled;
        if (!health.household_enabled) {
          const generation = ++generationRef.current;
          await loadState(generation);
          if (!current) return;
          setBooting(false);
          return;
        }
        const stored = readStoredSession();
        if (!stored) {
          generationRef.current += 1;
          setData(emptyState);
          setCurrentMember(null);
          setPendingIncomingRequests(0);
          setLoading(false);
          setProfileModal("sign-in");
          setBooting(false);
          return;
        }
        setMemberSession(stored);
        const generation = ++generationRef.current;
        await loadState(generation);
        if (!current) return;
        setBooting(false);
      } catch (reason) {
        if (!current) return;
        setError(reason instanceof Error ? reason.message : "Could not connect to Paisa");
        setLoading(false);
        setBooting(false);
      }
    })();
    return () => {
      current = false;
    };
  }, [loadState]);

  const selectProfile = useCallback(
    async (member: Member, token: string) => {
      const generation = ++generationRef.current;
      const session = { memberId: member.id, token };
      setMemberSession(session);
      storeSession(session);
      setProfileModal(null);
      setCurrentMember(null);
      setPendingIncomingRequests(0);
      setData(emptyState);
      setActiveTab(ledgerBatchId ? "ledger" : "command-center");
      setHistoryAccountId(null);
      setInvalidDateCorrection(false);
      setError(null);
      setNotice(null);
      await loadState(generation);
    },
    [ledgerBatchId, loadState],
  );

  const openProfileSwitch = useCallback(() => {
    setProfileModal(currentMember ? "switch" : "sign-in");
  }, [currentMember]);

  const closeProfileSwitch = useCallback(() => setProfileModal(null), []);

  const overviewForms = useOverviewForms(
    data,
    refresh,
    onMessage,
    currentMember,
    householdEnabled,
  );
  const memberContext = {
    householdEnabled,
    currentMember,
    pendingIncomingRequests,
    loading,
    openProfileSwitch,
    closeProfileSwitch,
    selectProfile,
  };

  return (
    <MemberContext.Provider value={memberContext}>
      <div className="app-shell">
      <header className="topbar">
        <a className="brand" href="/" aria-label="Paisa home">
          <span className="brand-mark">₹</span>
          <span>
            <strong>Paisa</strong>
            <small>a calmer money ledger</small>
          </span>
        </a>
        <div className="topbar-actions">
          {householdEnabled && currentMember && (
            <div className="profile-badge" data-testid="profile-badge">
              <span>
                <strong>{currentMember.name}</strong>
                {currentMember.is_designated && <small>Designated</small>}
              </span>
              <button
                className="text-button"
                data-testid="profile-switch"
                type="button"
                onClick={openProfileSwitch}
              >
                Switch profile
              </button>
            </div>
          )}
          <div className="local-badge">
            <span className="status-dot" />
            Local-first · SQLite
          </div>
        </div>
      </header>

      <nav className="main-nav" aria-label="Main navigation">
        <button
          data-testid="nav-command-center"
          className={activeTab === "command-center" || activeTab === "review" || activeTab === "transfer-review" ? "active" : ""}
          aria-current={activeTab === "command-center" ? "page" : undefined}
          type="button"
          onClick={() => setActiveTab("command-center")}
        >
          Command Center
        </button>
        <button
          data-testid="nav-accounts"
          className={activeTab === "accounts" ? "active" : ""}
          aria-current={activeTab === "accounts" ? "page" : undefined}
          type="button"
          onClick={() => {
            setHistoryAccountId(null);
            setActiveTab("accounts");
          }}
        >
          Accounts
        </button>
        <button
          data-testid="nav-overview"
          className={activeTab === "overview" ? "active" : ""}
          aria-current={activeTab === "overview" ? "page" : undefined}
          type="button"
          onClick={() => {
            setActiveTab("overview");
            setHistoryAccountId(null);
          }}
        >
          Overview
        </button>
        <button
          data-testid="nav-ledger"
          className={activeTab === "ledger" ? "active" : ""}
          aria-current={activeTab === "ledger" ? "page" : undefined}
          type="button"
          onClick={() => {
            setInvalidDateCorrection(false);
            setHistoryAccountId(null);
            setLedgerBatchId(null);
            setActiveTab("ledger");
          }}
        >
          Ledger
        </button>
        <button
          data-testid="nav-categories"
          className={activeTab === "categories" ? "active" : ""}
          aria-current={activeTab === "categories" ? "page" : undefined}
          type="button"
          onClick={() => setActiveTab("categories")}
        >
          Categories
        </button>
        <button
          data-testid="nav-labels"
          className={activeTab === "labels" ? "active" : ""}
          aria-current={activeTab === "labels" ? "page" : undefined}
          type="button"
          onClick={() => setActiveTab("labels")}
        >
          Labels
        </button>
        <button
          data-testid="nav-budgets"
          className={activeTab === "budgets" ? "active" : ""}
          aria-current={activeTab === "budgets" ? "page" : undefined}
          type="button"
          onClick={() => setActiveTab("budgets")}
        >
          Budgets
        </button>
        <button
          data-testid="nav-net-earnings"
          className={activeTab === "reports" ? "active" : ""}
          aria-current={activeTab === "reports" ? "page" : undefined}
          type="button"
          onClick={() => setActiveTab("reports")}
        >
          Net Earnings
        </button>
        <button
          data-testid="nav-items-summary"
          className={activeTab === "items" ? "active" : ""}
          aria-current={activeTab === "items" ? "page" : undefined}
          type="button"
          onClick={() => setActiveTab("items")}
        >
          Items Summary
        </button>
        <button
          data-testid="nav-label-report"
          className={activeTab === "label-report" ? "active" : ""}
          aria-current={activeTab === "label-report" ? "page" : undefined}
          type="button"
          onClick={() => setActiveTab("label-report")}
        >
          Label Report
        </button>
        <button
          data-testid="nav-balance-sheet"
          className={activeTab === "balance" ? "active" : ""}
          aria-current={activeTab === "balance" ? "page" : undefined}
          type="button"
          onClick={() => setActiveTab("balance")}
        >
          Balance Sheet
        </button>
        <button
          data-testid="nav-cash-flow"
          className={activeTab === "cash-flow" ? "active" : ""}
          aria-current={activeTab === "cash-flow" ? "page" : undefined}
          type="button"
          onClick={() => setActiveTab("cash-flow")}
        >
          Cash Flow &amp; Net Worth
        </button>
        <button
          data-testid="nav-card-summary"
          className={activeTab === "cards" ? "active" : ""}
          aria-current={activeTab === "cards" ? "page" : undefined}
          type="button"
          onClick={() => setActiveTab("cards")}
        >
          Card Summary
        </button>
      </nav>

      <main key={currentMember?.id ?? "signed-out"}>
        {(error || notice) && (
          <div
            className={`message ${error ? "message-error" : "message-success"}`}
            role={error ? "alert" : "status"}
          >
            <span>{error ? "!" : "✓"}</span>
            {error ?? notice}
          </div>
        )}

        {!currentMember ? (
          <section className="panel empty-state" data-testid="profile-loading">
            <h2>{booting ? "Loading Paisa…" : "Sign in to continue"}</h2>
            <p>{error ?? "Household profiles unlock this device’s shared ledger."}</p>
          </section>
        ) : (
          <>
        {(activeTab === "command-center" ||
          activeTab === "review" ||
          activeTab === "transfer-review" ||
          activeTab === "accounts") && (
          <CommandCenter
            screen={activeTab}
            onScreen={(screen) => setActiveTab(screen)}
            data={data}
            refresh={refresh}
            onMessage={onMessage}
            onOpenLedger={(_entryId, batchId) => {
              setHistoryAccountId(null);
              setLedgerBatchId(batchId ?? null);
              setActiveTab("ledger");
            }}
            onOpenAccountHistory={(accountId) => {
              setHistoryAccountId(accountId);
              setLedgerBatchId(null);
              setActiveTab("ledger");
            }}
            onOpenOverview={() => setActiveTab("overview")}
          />
        )}

        {activeTab === "overview" && (
          <Overview
            data={data}
            loading={loading}
            refresh={refresh}
            forms={overviewForms}
            onMessage={onMessage}
            onAccountHistory={(accountId) => {
              setHistoryAccountId(accountId);
              setActiveTab("ledger");
            }}
            onOpenLedger={() => setActiveTab("ledger")}
            onOpenCategories={() => setActiveTab("categories")}
          />
        )}

        {activeTab === "ledger" && (
          <section className="panel ledger-panel">
            <Ledger
              data={data}
              refresh={refresh}
              onMessage={onMessage}
              historyAccountId={historyAccountId}
              batchId={ledgerBatchId}
              invalidDateCorrection={invalidDateCorrection}
              budgetMonth={budgetMonth}
              onExitInvalidDateCorrection={() => {
                setInvalidDateCorrection(false);
                setActiveTab("budgets");
              }}
              onClearHistory={() => setHistoryAccountId(null)}
              onClearBatch={() => setLedgerBatchId(null)}
            />
          </section>
        )}

        {activeTab === "categories" && (
          <section className="panel ledger-panel">
            <CategoryManager data={data} refresh={refresh} onMessage={onMessage} />
          </section>
        )}

        {activeTab === "labels" && (
          <section className="panel ledger-panel">
            <LabelsManager data={data} refresh={refresh} onMessage={onMessage} />
          </section>
        )}

        {activeTab === "budgets" && (
          <section className="panel ledger-panel">
            <Budgets
              month={budgetMonth}
              onMonthChange={setBudgetMonth}
              onCorrectInvalidDates={() => {
                setHistoryAccountId(null);
                setInvalidDateCorrection(true);
                setActiveTab("ledger");
              }}
              onMessage={onMessage}
            />
          </section>
        )}

        {activeTab === "reports" && (
          <section className="panel ledger-panel">
            <NetEarnings />
          </section>
        )}

        {activeTab === "items" && (
          <section className="panel ledger-panel">
            <ItemsSummary />
          </section>
        )}

        {activeTab === "label-report" && (
          <section className="panel ledger-panel">
            <LabelReport />
          </section>
        )}

        {activeTab === "balance" && (
          <section className="panel ledger-panel">
            <BalanceSheet />
          </section>
        )}

        {activeTab === "cash-flow" && (
          <section className="panel ledger-panel">
            <CashFlowTrend />
          </section>
        )}

        {activeTab === "cards" && (
          <section className="panel ledger-panel">
            <CreditCardSummary accounts={data.accounts} />
          </section>
        )}
          </>
        )}
      </main>

      <footer>
        <span>Paisa · transactions, categories, budgets, and reports</span>
        <span>Amounts are stored as integer minor units (paise).</span>
      </footer>
      </div>
      {profileModal && (
        <ProfileModal
          mode={profileModal}
          onClose={profileModal === "switch" ? closeProfileSwitch : undefined}
          onSelect={selectProfile}
        />
      )}
    </MemberContext.Provider>
  );
}
