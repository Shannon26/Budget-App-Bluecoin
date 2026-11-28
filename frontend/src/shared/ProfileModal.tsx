import { useState, type FormEvent } from "react";
import { api } from "./api";
import Modal from "./Modal";
import type { Member } from "./types";

interface ProfileModalProps {
  mode: "sign-in" | "switch";
  onClose?: () => void;
  onSelect: (member: Member, token: string) => Promise<void>;
}

export default function ProfileModal({ mode, onClose, onSelect }: ProfileModalProps) {
  const [token, setToken] = useState("");
  const [members, setMembers] = useState<Member[]>([]);
  const [step, setStep] = useState<"token" | "member">("token");
  const [memberId, setMemberId] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const title = mode === "sign-in" ? "Sign in to Paisa" : "Switch profile";

  async function verifyToken(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!token.trim() || busy) return;
    setBusy(true);
    setError(null);
    try {
      const discovered = await api.discoverHouseholdMembers(token.trim());
      setMembers(discovered);
      setMemberId(discovered.length === 1 ? String(discovered[0].id) : "");
      setStep("member");
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : "Could not verify that token.");
    } finally {
      setBusy(false);
    }
  }

  async function chooseMember(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const member = members.find((candidate) => String(candidate.id) === memberId);
    if (!member || busy) return;
    setBusy(true);
    setError(null);
    try {
      await onSelect(member, token.trim());
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : "Could not select that profile.");
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal
      label={title}
      className="profile-modal"
      onClose={() => onClose?.()}
      dismissible={mode === "switch"}
    >
      <div className="panel-heading">
        <div>
          <p className="section-kicker">Household access</p>
          <h2>{title}</h2>
        </div>
        {mode === "switch" && (
          <button
            className="icon-button"
            type="button"
            aria-label="Close profile switcher"
            onClick={onClose}
            disabled={busy}
          >
            ×
          </button>
        )}
      </div>
      {step === "token" ? (
        <form className="stack-form" onSubmit={verifyToken}>
          <p className="field-hint">
            Enter the shared household token. Paisa will verify it before showing profile names.
          </p>
          <label>
            Household token
            <input
              data-testid="profile-token"
              type="password"
              autoComplete="off"
              value={token}
              onChange={(event) => setToken(event.target.value)}
              disabled={busy}
              required
            />
          </label>
          {error && (
            <div className="message message-error" role="alert">
              <span>!</span>
              {error}
            </div>
          )}
          <button
            className="primary-button"
            data-testid="profile-verify"
            type="submit"
            disabled={busy || !token.trim()}
          >
            {busy ? "Verifying…" : "Verify token"}
          </button>
        </form>
      ) : (
        <form className="stack-form" onSubmit={chooseMember}>
          <label>
            Profile
            <select
              data-testid="profile-member"
              value={memberId}
              onChange={(event) => setMemberId(event.target.value)}
              disabled={busy}
              required
            >
              <option value="">Choose a profile</option>
              {members.map((member) => (
                <option key={member.id} value={member.id}>
                  {member.name}
                  {member.is_designated ? " · Designated" : ""}
                </option>
              ))}
            </select>
          </label>
          {error && (
            <div className="message message-error" role="alert">
              <span>!</span>
              {error}
            </div>
          )}
          <div className="profile-modal-actions">
            <button
              className="primary-button"
              data-testid="profile-select"
              type="submit"
              disabled={busy || !memberId}
            >
              {busy ? "Opening…" : mode === "sign-in" ? "Sign in" : "Switch profile"}
            </button>
            <button
              className="secondary-button"
              type="button"
              disabled={busy}
              onClick={() => {
                setStep("token");
                setMemberId("");
                setError(null);
              }}
            >
              Use a different token
            </button>
          </div>
        </form>
      )}
    </Modal>
  );
}
