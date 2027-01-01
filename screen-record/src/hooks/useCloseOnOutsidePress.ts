import { useEffect, useRef } from "react";

/**
 * Closes a popover as soon as the pointer goes down outside it.
 *
 * Radix waits for the click that follows the press, so a drag that starts
 * outside keeps the popover (and any undo step it owns) open, and an element
 * that stops the click never closes it.
 */
export function useCloseOnOutsidePress(open: boolean, close: () => void) {
  const triggerRef = useRef<HTMLButtonElement>(null);
  const pressedInsideRef = useRef(false);
  const closeRef = useRef(close);
  useEffect(() => { closeRef.current = close; }, [close]);

  useEffect(() => {
    if (!open) return;
    const forgetPreviousPress = () => { pressedInsideRef.current = false; };
    const closeWhenOutside = (event: PointerEvent) => {
      // A touch may still become a scroll, so Radix's wait for a tap is right there.
      if (event.pointerType === "touch" || pressedInsideRef.current) return;
      if (triggerRef.current?.contains(event.target as Node)) return;
      closeRef.current();
    };
    document.addEventListener("pointerdown", forgetPreviousPress, true);
    document.addEventListener("pointerdown", closeWhenOutside);
    return () => {
      document.removeEventListener("pointerdown", forgetPreviousPress, true);
      document.removeEventListener("pointerdown", closeWhenOutside);
    };
  }, [open]);

  return {
    triggerRef,
    /** React events cross portals, so this also covers popovers nested in the content. */
    contentProps: { onPointerDownCapture: () => { pressedInsideRef.current = true; } },
  };
}
