import { useState } from "react";
import { useMemberContext } from "../../shared/MemberContext";
import type { AccountScope } from "../../shared/types";

export function useAccountScope() {
  return useState<AccountScope>("household");
}

export default function ScopeToggle({
  value,
  onChange,
}: {
  value: AccountScope;
  onChange: (scope: AccountScope) => void;
}) {
  const { householdEnabled } = useMemberContext();
  if (!householdEnabled) return null;
  return (
    <div className="segmented scope-toggle" aria-label="Account scope">
      <button
        type="button"
        data-testid="scope-household"
        className={value === "household" ? "active" : ""}
        aria-pressed={value === "household"}
        onClick={() => onChange("household")}
      >
        All household
      </button>
      <button
        type="button"
        data-testid="scope-mine"
        className={value === "mine" ? "active" : ""}
        aria-pressed={value === "mine"}
        onClick={() => onChange("mine")}
      >
        My accounts
      </button>
    </div>
  );
}
