import { Loader2, Trash2 } from "lucide-react";
import { Button } from "./ui/button";
import type { QueueItem } from "../hooks/use-download-queue";

export interface DeleteConfirmationState {
  type: "single" | "completed" | "all";
  item?: QueueItem;
}

interface DeleteConfirmModalProps {
  confirmation: DeleteConfirmationState | null;
  completedCount: number;
  deleteFromStorage: boolean;
  isDeleting: boolean;
  onDeleteFromStorageChange: (checked: boolean) => void;
  onCancel: () => void;
  onConfirm: () => void;
}

export function DeleteConfirmModal({
  confirmation,
  completedCount,
  deleteFromStorage,
  isDeleting,
  onDeleteFromStorageChange,
  onCancel,
  onConfirm,
}: DeleteConfirmModalProps) {
  if (!confirmation) return null;

  return (
    <div
      onClick={(e) => {
        if (e.target === e.currentTarget) onCancel();
      }}
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 backdrop-blur-sm p-4 animate-in fade-in duration-150"
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby="delete-dialog-title"
        tabIndex={-1}
        className="bg-card border border-border/80 rounded-2xl p-4 sm:p-5 max-w-sm sm:max-w-md w-full shadow-2xl animate-in zoom-in-95 duration-150 space-y-4 outline-none focus:outline-none"
      >
        <div className="flex items-center gap-3">
          <div className="w-10 h-10 rounded-xl bg-destructive/15 text-destructive flex items-center justify-center shrink-0">
            <Trash2 className="h-5 w-5" />
          </div>
          <div className="min-w-0">
            <h3 id="delete-dialog-title" className="font-bold text-sm text-foreground">
              {confirmation.type === "single"
                ? "Delete Download Task"
                : confirmation.type === "completed"
                ? "Clear Completed Downloads"
                : "Clear All Queue Tasks"}
            </h3>
            <p className="text-xs text-muted-foreground mt-0.5 truncate">
              {confirmation.type === "single"
                ? confirmation.item?.file.name
                : confirmation.type === "completed"
                ? `${completedCount} completed item(s)`
                : "All tasks in the download queue"}
            </p>
          </div>
        </div>

        <p className="text-xs text-muted-foreground leading-relaxed">
          {confirmation.type === "single"
            ? "Are you sure you want to remove this item from the download queue?"
            : confirmation.type === "completed"
            ? "Are you sure you want to clear all completed downloads from the queue?"
            : "Are you sure you want to stop and remove all tasks from the download queue?"}
        </p>

        {(confirmation.type === "single" || confirmation.type === "completed") && (
          <label className="flex items-center gap-2 p-2.5 rounded-lg border border-border/60 bg-muted/20 cursor-pointer text-xs select-none hover:bg-muted/30 transition-colors">
            <input
              type="checkbox"
              checked={deleteFromStorage}
              onChange={(e) => onDeleteFromStorageChange(e.target.checked)}
              className="rounded border-border text-primary focus:ring-primary h-4 w-4"
            />
            <span className="font-medium text-foreground">
              Also permanently delete downloaded file(s) from device storage
            </span>
          </label>
        )}

        <div className="flex items-center justify-end gap-2 pt-2 border-t border-border/50">
          <Button
            variant="outline"
            size="sm"
            className="h-8 text-xs px-3.5"
            onClick={onCancel}
            disabled={isDeleting}
          >
            Cancel
          </Button>
          <Button
            variant="destructive"
            size="sm"
            className="h-8 text-xs px-4 gap-1.5"
            onClick={onConfirm}
            disabled={isDeleting}
          >
            {isDeleting ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin" />
            ) : (
              <Trash2 className="h-3.5 w-3.5" />
            )}
            {isDeleting ? "Deleting..." : "Delete"}
          </Button>
        </div>
      </div>
    </div>
  );
}
