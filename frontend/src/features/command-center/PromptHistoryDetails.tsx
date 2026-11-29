import type { DraftPrompt } from "../../shared/types";
import { assistantThinkingForSubmission, ownPrompts } from "./draft";

export function ModelThinkingDetails({
  thinking,
  label = "Model thinking",
}: {
  thinking: string | null;
  label?: string;
}) {
  if (!thinking) return null;
  return (
    <details className="cc-thinking" data-testid="cc-model-thinking">
      <summary>{label}</summary>
      <pre className="cc-thinking-body">{thinking}</pre>
    </details>
  );
}

export function PromptHistoryDetails({ prompts }: { prompts: DraftPrompt[] }) {
  const memberPrompts = ownPrompts(prompts);
  return (
    <details className="cc-history" data-testid="cc-prompt-history">
      <summary>Prompt history</summary>
      {memberPrompts.length === 0 ? (
        <p>No prompts in this draft yet.</p>
      ) : (
        <ol>
          {memberPrompts.map((prompt) => {
            const turnThinking = assistantThinkingForSubmission(prompts, prompt.submission_id);
            return (
              <li key={`${prompt.submission_id}-${prompt.seq}`}>
                <div className="cc-history-item">
                  <span>{prompt.text}</span>
                  {turnThinking && (
                    <details className="cc-history-thinking">
                      <summary>Model thinking</summary>
                      <pre className="cc-thinking-body">{turnThinking}</pre>
                    </details>
                  )}
                </div>
                <time dateTime={prompt.created_at}>{prompt.created_at.slice(0, 10)}</time>
              </li>
            );
          })}
        </ol>
      )}
    </details>
  );
}
