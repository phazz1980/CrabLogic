import { renderToStaticMarkup } from "react-dom/server";
import { expect, it } from "vitest";
import { UartDialog } from "@/components/UartDialog";

it("renders shared UART Markdown help next to the port controls", () => {
  const html = renderToStaticMarkup(<UartDialog config={{
    number: 2, speed: 9600, format: "8N1", rx: 16, tx: 17, de: -1, rx_buffer: 256,
  }} onClose={() => {}} onSaved={async () => {}} />);
  expect(html).toContain('aria-label="Справка UART"');
  expect(html).toContain("<table");
  expect(html).toContain("Управление со схемы");
  expect(html).toMatch(/<code[^>]*>new_speed<\/code>/);
});
