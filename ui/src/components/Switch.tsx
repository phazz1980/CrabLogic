import { cn } from "@/lib/utils";

/** A small on/off switch for the rows of the tree (services), as `dialogs::toggle_switch` in egui. */
export function Switch({
  checked,
  onChange,
  label,
  disabled,
}: {
  checked: boolean;
  onChange: (on: boolean) => void;
  label: string;
  disabled?: boolean;
}) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      title={label}
      disabled={disabled}
      onClick={(e) => {
        e.stopPropagation();
        onChange(!checked);
      }}
      onDoubleClick={(e) => e.stopPropagation()}
      className={cn(
        "relative h-4 w-7 shrink-0 rounded-full transition-colors outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-40",
        checked ? "bg-[var(--md-primary)]" : "bg-[var(--md-outline-variant)]",
      )}
    >
      <span
        className={cn(
          "absolute top-0.5 size-3 rounded-full bg-white shadow transition-[left]",
          checked ? "left-3.5" : "left-0.5",
        )}
      />
    </button>
  );
}
