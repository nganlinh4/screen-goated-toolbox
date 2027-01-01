import * as Popover from "@radix-ui/react-popover";
import { fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { describe, expect, it } from "vitest";
import { useCloseOnOutsidePress } from "@/hooks/useCloseOnOutsidePress";

function TestPopover({ name, children }: { name: string; children?: React.ReactNode }) {
  const [open, setOpen] = useState(false);
  const { triggerRef, contentProps } = useCloseOnOutsidePress(open, () => setOpen(false));
  return (
    <Popover.Root open={open} onOpenChange={setOpen}>
      <Popover.Trigger ref={triggerRef}>{name}</Popover.Trigger>
      <Popover.Portal>
        <Popover.Content aria-label={`${name} panel`} {...contentProps}>
          <button>{name} body</button>
          {children}
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
  );
}

const panel = (name: string) => screen.queryByRole("dialog", { name: `${name} panel`, hidden: true });
const press = (target: Element, pointerType = "mouse") => fireEvent.pointerDown(target, { button: 0, pointerType });

describe("useCloseOnOutsidePress", () => {
  it("closes on the press itself, before any release or click", () => {
    render(<TestPopover name="Color" />);
    fireEvent.click(screen.getByRole("button", { name: "Color" }));
    expect(panel("Color")).not.toBeNull();
    press(document.body);
    expect(panel("Color")).toBeNull();
  });

  it("stays open for presses on its content, its trigger and a touch that may scroll", () => {
    render(<TestPopover name="Color" />);
    const trigger = screen.getByRole("button", { name: "Color" });
    fireEvent.click(trigger);
    press(screen.getByRole("button", { name: "Color body" }));
    press(trigger);
    press(document.body, "touch");
    expect(panel("Color")).not.toBeNull();
  });

  it("keeps the outer popover open while a nested one is used, then closes both", () => {
    render(<TestPopover name="Outer"><TestPopover name="Inner" /></TestPopover>);
    fireEvent.click(screen.getByRole("button", { name: "Outer" }));
    fireEvent.click(screen.getByRole("button", { name: "Inner" }));
    press(screen.getByRole("button", { name: "Inner body" }));
    expect(panel("Inner")).not.toBeNull();
    expect(panel("Outer")).not.toBeNull();
    press(document.body);
    expect(panel("Inner")).toBeNull();
    expect(panel("Outer")).toBeNull();
  });
});
