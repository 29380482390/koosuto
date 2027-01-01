import { useEffect, useState } from "react";
import { Minus, Square, Copy, X } from "lucide-react";
import { getCurrentWindow } from "@tauri-apps/api/window";

export function WindowControls() {
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    let unlisten: (() => void) | null = null;
    try {
      const win = getCurrentWindow();
      win
        .isMaximized()
        .then(setMaximized)
        .catch(() => {});
      win
        .onResized(() => {
          win
            .isMaximized()
            .then(setMaximized)
            .catch(() => {});
        })
        .then((fn) => {
          unlisten = fn;
        })
        .catch(() => {});
    } catch {
      // non-Tauri browser preview
    }
    return () => {
      unlisten?.();
    };
  }, []);

  const handleMinimize = () => {
    try {
      getCurrentWindow().minimize().catch(() => {});
    } catch {}
  };

  const handleToggleMaximize = () => {
    try {
      const win = getCurrentWindow();
      win
        .toggleMaximize()
        .then(() => win.isMaximized().then(setMaximized))
        .catch(() => {});
    } catch {}
  };

  const handleClose = () => {
    try {
      getCurrentWindow().close().catch(() => {});
    } catch {}
  };

  return (
    <div
      className="flex items-center shrink-0 pl-1.5 ml-0.5 border-l border-border/65"
      data-tauri-drag-region="false"
    >
      <div className="pill-group pill-compact">
        <button
          type="button"
          onClick={handleMinimize}
          className="pill-btn h-8 w-8 sm:h-9 sm:w-9 px-0 bg-window/75 text-muted hover:text-fg cursor-pointer"
          title="Minimize"
        >
          <Minus className="h-3.5 w-3.5" />
        </button>
        <button
          type="button"
          onClick={handleToggleMaximize}
          className="pill-btn h-8 w-8 sm:h-9 sm:w-9 px-0 bg-window/75 text-muted hover:text-fg cursor-pointer"
          title={maximized ? "Restore" : "Maximize"}
        >
          {maximized ? (
            <Copy className="h-3 w-3" />
          ) : (
            <Square className="h-3 w-3" />
          )}
        </button>
        <button
          type="button"
          onClick={handleClose}
          className="pill-btn h-8 w-8 sm:h-9 sm:w-9 px-0 bg-window/75 text-muted hover:bg-danger hover:text-white hover:!border-danger cursor-pointer"
          title="Close"
        >
          <X className="h-3.5 w-3.5" />
        </button>
      </div>
    </div>
  );
}
