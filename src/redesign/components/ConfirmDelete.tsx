// ConfirmDelete — the one delete-confirmation popup used everywhere
// delete appears (History, Saved, Downloads, files). Fresh code,
// fake-glass surface (no live blur), plain words.

import { Trash2 } from 'lucide-react'

export interface ConfirmDeleteRequest {
  title: string
  message: string
  confirmLabel?: string
  onConfirm: () => void
}

export function ConfirmDelete({
  request,
  onCancel,
}: {
  request: ConfirmDeleteRequest
  onCancel: () => void
}) {
  return (
    <div
      className="fixed inset-0 z-[70] bg-black/70 flex items-end sm:items-center justify-center px-4 pb-[max(1rem,env(safe-area-inset-bottom))]"
      onClick={onCancel}
      role="presentation"
    >
      <div
        role="alertdialog"
        aria-modal="true"
        aria-label={request.title}
        onClick={(e) => e.stopPropagation()}
        className="bc-glass w-full max-w-sm rounded-3xl p-5 space-y-4"
      >
        <div className="flex items-start gap-3">
          <span className="w-10 h-10 rounded-full bg-rose-500/15 text-rose-300 flex items-center justify-center shrink-0">
            <Trash2 className="w-4.5 h-4.5" />
          </span>
          <div className="min-w-0">
            <h2 className="text-[15px] font-semibold text-white leading-snug">{request.title}</h2>
            <p className="text-[13px] text-zinc-400 leading-relaxed mt-1">{request.message}</p>
          </div>
        </div>
        <div className="grid grid-cols-2 gap-2.5">
          <button
            type="button"
            onClick={onCancel}
            className="h-11 rounded-full bg-white/[0.08] text-sm font-medium text-zinc-100 active:scale-[0.98] transition-transform"
          >
            Cancel
          </button>
          <button
            type="button"
            onClick={() => {
              request.onConfirm()
              onCancel()
            }}
            className="h-11 rounded-full bg-rose-500 text-sm font-semibold text-white active:scale-[0.98] transition-transform"
          >
            {request.confirmLabel ?? 'Delete'}
          </button>
        </div>
      </div>
    </div>
  )
}
