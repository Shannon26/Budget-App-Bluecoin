import { createContext, useContext } from "react";
import type { Member } from "./types";

export interface MemberContextValue {
  householdEnabled: boolean;
  currentMember: Member | null;
  pendingIncomingRequests: number;
  loading: boolean;
  openProfileSwitch: () => void;
  closeProfileSwitch: () => void;
  selectProfile: (member: Member, token: string) => Promise<void>;
}

export const MemberContext = createContext<MemberContextValue | null>(null);

export function useMemberContext(): MemberContextValue {
  const value = useContext(MemberContext);
  if (!value) throw new Error("MemberContext is unavailable");
  return value;
}
