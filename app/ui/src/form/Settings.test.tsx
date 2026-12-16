import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import App from "../App";
import { fakeBackend, settingsView } from "../test-backend";

async function open(b = fakeBackend()) {
  render(<App backend={b} />);
  fireEvent.click(screen.getByRole("button", { name: "Settings" }));
  await screen.findByRole("heading", { name: "Cache folder" });
  return b;
}
const click = (name: string) => fireEvent.click(screen.getByRole("button", { name }));

describe("Settings", () => {
  it("shows the folder, the usage by area and the free space", async () => {
    await open();
    expect(screen.getByText("C:\\cache\\alg")).toBeInTheDocument();
    expect(document.querySelector(".usage")).toHaveTextContent(
      "10.0 MB used, 3 days of flight data · 366.5 GB free on the drive",
    );
    expect(document.querySelector(".usage-key")).toHaveTextContent(
      /Traces 900 kB.*Aircraft database 8\.9 MB/,
    );
    click("Close settings");
    expect(screen.queryByRole("heading", { name: "Settings" })).toBeNull();
  });

  it("says how much a date range holds before removing it", async () => {
    const b = await open();
    click("Clear a date range…");
    fireEvent.change(screen.getByLabelText("Last day to clear"), {
      target: { value: "2024-12-31" },
    });
    const confirm = screen.getByRole("group", { name: "Confirm clearing" });
    expect(confirm).toHaveTextContent("Remove 2 days (600 kB)?");
    expect(b.clearCache).not.toHaveBeenCalled();
    click("Remove");
    expect(await screen.findByText("Removed 2 days, 600 kB.")).toBeInTheDocument();
    expect(b.clearCache).toHaveBeenCalledWith({
      kind: "days",
      from: "2023-05-01",
      to: "2024-12-31",
    });
  });

  it("clears everything only after confirming", async () => {
    const b = await open();
    click("Clear all…");
    expect(screen.getByText(/Remove all downloaded data \(10\.0 MB\)\?/)).toBeInTheDocument();
    click("Cancel");
    expect(b.clearCache).not.toHaveBeenCalled();
    click("Clear all…");
    click("Remove");
    expect(await screen.findByRole("status")).toBeInTheDocument();
    expect(b.clearCache).toHaveBeenCalledWith({ kind: "all" });
  });

  it("saves the limits and refuses a bad number", async () => {
    const b = await open();
    fireEvent.click(screen.getByLabelText("Keep the cache under"));
    const size = screen.getByLabelText("Largest cache size in MB");
    fireEvent.change(size, { target: { value: "0" } });
    expect(screen.getByRole("button", { name: "Save rules" })).toBeDisabled();
    fireEvent.change(size, { target: { value: "250" } });
    click("Save rules");
    expect(await screen.findByText("Rules saved.")).toBeInTheDocument();
    expect(b.setRetention).toHaveBeenCalledWith({ max_bytes: 250_000_000, max_age_days: null });
  });

  it("moves to another folder, and stays when cancelled", async () => {
    const b = await open();
    click("Change…");
    expect(await screen.findByText(/The cache is now in D:\\data\\alg\./)).toBeInTheDocument();
    expect(screen.getByText(/cache: D:\\data\\alg/)).toBeInTheDocument();
    b.chooseCacheDir.mockResolvedValueOnce(null);
    click("Change…");
    const reset = screen.getByRole("button", { name: "Use the default" });
    await waitFor(() => expect(reset).toBeEnabled());
    expect(screen.queryByRole("status")).toBeNull();
    fireEvent.click(reset);
    expect(await screen.findByText(/The cache is now in C:\\cache\\alg\./)).toBeInTheDocument();
  });

  it("shows why the chosen folder is not used", async () => {
    const b = fakeBackend();
    b.settingsView.mockResolvedValue(
      settingsView({ note: "The cache folder E:\\x could not be opened" }),
    );
    await open(b);
    expect(screen.getByText(/E:\\x could not be opened/)).toBeInTheDocument();
  });
});
