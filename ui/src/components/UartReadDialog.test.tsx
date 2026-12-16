import { renderToStaticMarkup } from "react-dom/server";
import { expect, it } from "vitest";
import { UartReadDialog } from "./UartReadDialog";
const render = (ports: number[]) => renderToStaticMarkup(<UartReadDialog ports={ports} onClose={() => {}} onSaved={async () => {}} />);
it("offers only free ports and disables saving without a choice", () => {
  const html = render([2, -1]);
  expect(html).toContain(">UART2<");
  expect(html).toContain(">USB<");
  expect(html).not.toContain(">UART1<");
  expect(html).toMatch(/<button[^>]*type="submit"[^>]*disabled/);
});
it("keeps Save disabled when every port is occupied", () => {
  const html = render([]);
  expect(html).toContain("Свободных портов для чтения нет.");
  expect(html).toMatch(/<button[^>]*type="submit"[^>]*disabled/);
});
