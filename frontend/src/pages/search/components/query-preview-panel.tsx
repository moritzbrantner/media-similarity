import { FileAudio, FileText, ImageIcon, Search } from "lucide-react";

type QueryPreviewPanelProps = {
  previewIsAudio: boolean;
  previewIsPdf: boolean;
  previewIsText: boolean;
  previewIsVideo: boolean;
  previewUrl: string | null;
};

export function QueryPreviewPanel(props: QueryPreviewPanelProps) {
  return (
    <section className="grid min-h-72 overflow-hidden rounded-lg border border-neutral-300 bg-white shadow-sm">
      <QueryPreview {...props} />
    </section>
  );
}

function QueryPreview({
  previewIsAudio,
  previewIsPdf,
  previewIsText,
  previewIsVideo,
  previewUrl,
}: QueryPreviewPanelProps) {
  if (!previewUrl) {
    const { Icon, label } = queryPlaceholder(previewIsText, previewIsPdf);
    return (
      <div className="flex flex-col items-center justify-center gap-3 bg-neutral-50 p-8 text-center text-neutral-500">
        <Icon className="size-12" aria-hidden="true" />
        <span className="text-sm font-medium">{label}</span>
      </div>
    );
  }

  if (previewIsVideo) {
    return (
      <video
        className="h-full max-h-[420px] w-full bg-black object-contain"
        controls
        src={previewUrl}
      />
    );
  }

  if (previewIsAudio) {
    return (
      <div className="flex h-full min-h-72 flex-col items-center justify-center gap-4 bg-neutral-50 p-8">
        <FileAudio className="size-12 text-neutral-500" aria-hidden="true" />
        <audio className="w-full max-w-xl" controls src={previewUrl} />
      </div>
    );
  }

  return (
    <img
      alt="Query preview"
      className="h-full max-h-[420px] w-full object-contain"
      src={previewUrl}
    />
  );
}

function queryPlaceholder(previewIsText: boolean, previewIsPdf: boolean) {
  if (previewIsText) {
    return { Icon: Search, label: "Text query selected" };
  }
  if (previewIsPdf) {
    return { Icon: FileText, label: "PDF query selected" };
  }
  return { Icon: ImageIcon, label: "No query media selected" };
}
