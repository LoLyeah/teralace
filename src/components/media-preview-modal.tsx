import { Film, X } from "lucide-react";
import { Button } from "./ui/button";

interface MediaPreviewModalProps {
  url: string | null;
  name: string | null;
  onClose: () => void;
}

export function MediaPreviewModal({ url, name, onClose }: MediaPreviewModalProps) {
  if (!url) return null;

  return (
    <div
      onClick={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/80 backdrop-blur-md p-3 sm:p-4 animate-in fade-in duration-200"
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby="preview-modal-title"
        tabIndex={-1}
        className="bg-background border border-border/80 rounded-2xl overflow-hidden w-full max-w-[820px] max-h-[90dvh] shadow-2xl flex flex-col animate-in zoom-in-95 duration-200 outline-none focus:outline-none"
      >
        <div className="flex items-center justify-between p-3 sm:p-3.5 px-3.5 sm:px-4 border-b bg-card">
          <div className="flex items-center gap-2 min-w-0 pr-2">
            <Film className="h-4 w-4 text-primary shrink-0" aria-hidden="true" />
            <span id="preview-modal-title" className="font-medium text-xs truncate">
              {name}
            </span>
            <span className="text-[10px] bg-primary/10 text-primary border border-primary/20 px-1.5 py-0.2 rounded font-mono shrink-0">
              Live Stream
            </span>
          </div>
          <Button
            variant="ghost"
            size="icon"
            className="h-8 w-8 text-muted-foreground hover:text-foreground"
            onClick={onClose}
            aria-label="Close preview"
          >
            <X className="h-4 w-4" />
          </Button>
        </div>
        <div className="bg-black flex items-center justify-center min-h-[220px] sm:min-h-[320px] max-h-[75dvh]">
          <video
            src={url}
            controls
            autoPlay
            className="max-h-[75dvh] w-full object-contain"
          />
        </div>
      </div>
    </div>
  );
}
