import { Button } from "@moritzbrantner/ui";
import { AlertCircle, AlertTriangle, CheckCircle2, CircleOff, Cloud, Loader2 } from "lucide-react";
import type { ReactNode } from "react";
import { Message } from "../../../../components/status-message";
import type { ModelRuntimeStatus } from "../../../../types";

export function ModelStatusPanel({
  actionPendingRole,
  degradedRoles,
  error,
  loading,
  models,
  onDownloadAll,
  onDownload,
  onDisable,
  onEnable,
  requiredRoles,
}: {
  actionPendingRole?: string;
  degradedRoles?: string[];
  error: Error | null;
  loading: boolean;
  models: ModelRuntimeStatus[];
  onDownloadAll: () => void;
  onDownload: (role: string, model?: string | null) => void;
  onDisable: (role: string) => void;
  onEnable: (role: string, model?: string | null) => void;
  requiredRoles?: string[];
}) {
  const downloadingAll = actionPendingRole === "all";

  let content: ReactNode;
  if (loading) {
    content = (
      <div className="mt-3 flex items-center gap-2 text-sm text-neutral-600">
        <Loader2 className="size-4 animate-spin" aria-hidden="true" />
        <span>Checking models.</span>
      </div>
    );
  } else if (error) {
    content = (
      <div className="mt-3">
        <Message icon={<AlertCircle className="size-4" />} text={error.message} tone="error" />
      </div>
    );
  } else {
    content = (
      <div className="mt-3 grid gap-3">
        {models.map((model) => (
          <ModelStatusCard
            key={model.role}
            model={model}
            onDownload={onDownload}
            onDisable={onDisable}
            onEnable={onEnable}
            pending={downloadingAll || actionPendingRole === model.role}
            requiredBySources={requiredRoles?.includes(model.role) ?? false}
            sourceDegraded={degradedRoles?.includes(model.role) ?? false}
          />
        ))}
      </div>
    );
  }

  return (
    <section className="rounded-lg border border-neutral-300 bg-white p-4 shadow-sm">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h2 className="text-sm font-semibold text-neutral-950">Model Status</h2>
        <Button
          variant="outline"
          className="inline-flex h-8 items-center justify-center gap-2 rounded-md border border-neutral-300 bg-white px-2 text-xs font-semibold text-neutral-800 transition hover:border-neutral-500 hover:bg-neutral-50 disabled:cursor-wait disabled:opacity-60"
          disabled={downloadingAll || loading || models.length === 0}
          onClick={onDownloadAll}
          type="button"
        >
          {downloadingAll ? (
            <Loader2 className="size-3.5 animate-spin" aria-hidden="true" />
          ) : (
            <Cloud className="size-3.5" aria-hidden="true" />
          )}
          <span>Download every model</span>
        </Button>
      </div>
      {content}
    </section>
  );
}

const MODEL_STATE_CLASSES = {
  active: "border-emerald-200 bg-emerald-50 text-emerald-800",
  blocking: "border-red-200 bg-red-50 text-red-800",
  cached: "border-sky-200 bg-sky-50 text-sky-800",
  missing: "border-amber-200 bg-amber-50 text-amber-800",
};

function modelState(model: ModelRuntimeStatus): keyof typeof MODEL_STATE_CLASSES {
  if (model.active) {
    return "active";
  }
  if (model.blocking) {
    return "blocking";
  }
  return model.cached ? "cached" : "missing";
}

function ModelStatusCard({
  model,
  onDownload,
  onDisable,
  onEnable,
  pending,
  requiredBySources,
  sourceDegraded,
}: {
  model: ModelRuntimeStatus;
  onDownload: (role: string, model?: string | null) => void;
  onDisable: (role: string) => void;
  onEnable: (role: string, model?: string | null) => void;
  pending: boolean;
  requiredBySources: boolean;
  sourceDegraded: boolean;
}) {
  const actionLabel = model.active ? "Disable" : "Enable";
  const state = modelState(model);

  return (
    <article className="rounded-md border border-neutral-200 bg-neutral-50 p-3">
      <div className="flex items-start justify-between gap-3">
        <div className="min-w-0">
          <h3 className="text-sm font-semibold text-neutral-950">{model.label}</h3>
          <p className="mt-1 truncate text-xs text-neutral-600" title={model.configured}>
            {model.configured}
          </p>
        </div>
        <span
          className={`shrink-0 rounded-md border px-2 py-1 text-xs font-semibold ${MODEL_STATE_CLASSES[state]}`}
        >
          {state}
        </span>
      </div>
      <ModelActionNotice model={model} />
      {requiredBySources ? (
        <div className="mt-2 flex items-start gap-2 rounded-md border border-sky-200 bg-sky-50 px-2 py-2 text-xs text-sky-800">
          <AlertCircle className="mt-0.5 size-3.5 shrink-0" aria-hidden="true" />
          <span>
            {sourceDegraded
              ? "Required by current sources. Items that need this role fail to index until it is active."
              : "Required by current sources."}
          </span>
        </div>
      ) : null}
      {model.detail ? <p className="mt-2 text-xs text-neutral-600">{model.detail}</p> : null}
      <div className="mt-3 flex flex-wrap gap-2">
        <Button
          variant="outline"
          className="inline-flex h-8 items-center justify-center gap-2 rounded-md border border-neutral-300 bg-white px-2 text-xs font-semibold text-neutral-800 transition hover:border-neutral-500 hover:bg-neutral-50 disabled:cursor-wait disabled:opacity-60"
          disabled={pending || model.cached}
          onClick={() => onDownload(model.role, model.configured)}
          type="button"
        >
          {pending && !model.cached ? (
            <Loader2 className="size-3.5 animate-spin" aria-hidden="true" />
          ) : (
            <Cloud className="size-3.5" aria-hidden="true" />
          )}
          <span>Download</span>
        </Button>
        <Button
          variant="outline"
          className="inline-flex h-8 items-center justify-center gap-2 rounded-md border border-neutral-300 bg-white px-2 text-xs font-semibold text-neutral-800 transition hover:border-neutral-500 hover:bg-neutral-50 disabled:cursor-not-allowed disabled:opacity-60"
          disabled={pending || (!model.active && !model.cached)}
          onClick={() =>
            model.active ? onDisable(model.role) : onEnable(model.role, model.configured)
          }
          type="button"
        >
          <ModelToggleIcon model={model} pending={pending} />
          <span>{actionLabel}</span>
        </Button>
      </div>
    </article>
  );
}

function ModelActionNotice({ model }: { model: ModelRuntimeStatus }) {
  if (model.blocking) {
    return (
      <div className="mt-2 flex items-start gap-2 rounded-md border border-red-200 bg-red-50 px-2 py-2 text-xs text-red-800">
        <AlertTriangle className="mt-0.5 size-3.5 shrink-0" aria-hidden="true" />
        <span>This required model blocks indexing and search until it is downloaded.</span>
      </div>
    );
  }

  if (model.required_action) {
    return (
      <div className="mt-2 flex items-start gap-2 rounded-md border border-amber-200 bg-amber-50 px-2 py-2 text-xs text-amber-800">
        <AlertCircle className="mt-0.5 size-3.5 shrink-0" aria-hidden="true" />
        <span>This model is enabled but needs {model.required_action} before analysis runs.</span>
      </div>
    );
  }

  return null;
}

function ModelToggleIcon({ model, pending }: { model: ModelRuntimeStatus; pending: boolean }) {
  if (pending && (model.active || model.cached)) {
    return <Loader2 className="size-3.5 animate-spin" aria-hidden="true" />;
  }
  if (model.active) {
    return <CircleOff className="size-3.5" aria-hidden="true" />;
  }
  return <CheckCircle2 className="size-3.5" aria-hidden="true" />;
}
