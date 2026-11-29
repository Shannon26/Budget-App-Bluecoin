import type { Draft, DraftQuestion } from "../../shared/types";

interface DraftQuestionPanelProps {
  question: DraftQuestion;
  draft: Draft;
  value: string;
  onChange: (value: string) => void;
  onSubmit: () => void;
  onChooseTarget: (rowId: string) => void;
  busy: boolean;
  inputTestId: string;
  submitTestId: string;
  retrying?: boolean;
}

export default function DraftQuestionPanel({
  question,
  draft,
  value,
  onChange,
  onSubmit,
  onChooseTarget,
  busy,
  inputTestId,
  submitTestId,
  retrying = false,
}: DraftQuestionPanelProps) {
  const request = [...draft.prompts]
    .reverse()
    .find(
      (prompt) =>
        prompt.submission_id === question.submission_id &&
        (prompt.role === "member" || prompt.role === "user"),
    );
  const requestText = request?.text ?? question.pending_text;
  const showPending = Boolean(
    question.pending_text && question.pending_text !== requestText,
  );
  const showContext = Boolean(
    question.context &&
      question.context !== requestText &&
      question.context !== question.pending_text,
  );

  return (
    <div className="cc-card cc-question" data-testid="cc-question">
      <div className="cc-question-heading">
        <p className="section-kicker">Draft question</p>
        <h3>{question.text}</h3>
      </div>
      {(requestText || question.context) && (
        <div className="cc-question-context" data-testid="cc-question-context">
          {requestText && (
            <p>
              <span>Request</span>
              <q>{requestText}</q>
            </p>
          )}
          {showPending && (
            <p>
              <span>Pending change</span>
              <q>{question.pending_text}</q>
            </p>
          )}
          {showContext && (
            <p>
              <span>Affected item</span>
              <strong>{question.context}</strong>
            </p>
          )}
        </div>
      )}
      {question.kind === "target" && (question.targets?.length ?? 0) > 0 && (
        <div className="cc-question-choices" role="group" aria-label="Choose a draft item">
          {question.targets?.map((target, index) => (
            <button
              key={target.row_id}
              className="cc-button cc-question-choice"
              data-testid="cc-question-target"
              type="button"
              disabled={busy}
              aria-label={`Choice ${index + 1}: ${target.label}`}
              onClick={() => onChooseTarget(target.row_id)}
            >
              <span className="cc-choice-number">{index + 1}</span>
              <span>{target.label}</span>
            </button>
          ))}
        </div>
      )}
      <label className="cc-field-label" htmlFor={`${inputTestId}-input`}>
        {question.kind === "target" ? "Or answer in your own words" : "Your answer"}
      </label>
      <textarea
        id={`${inputTestId}-input`}
        data-testid={inputTestId}
        className="cc-question-reply"
        rows={2}
        autoFocus={question.kind !== "target"}
        value={value}
        placeholder={question.kind === "target" ? "For example: the lunch one" : "Type the missing detail"}
        onChange={(event) => onChange(event.target.value)}
      />
      <button
        className="primary-button cc-question-submit"
        data-testid={submitTestId}
        type="button"
        disabled={busy || !value.trim()}
        onClick={onSubmit}
      >
        {busy ? "Updating…" : retrying ? "Retry update" : "Update draft"}
      </button>
    </div>
  );
}
