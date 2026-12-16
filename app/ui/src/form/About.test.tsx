import { fireEvent, render, screen } from "@testing-library/react";
import App from "../App";
import { fakeBackend } from "../test-backend";

describe("About", () => {
  it("shows the versions, the licences and the data notices", async () => {
    const b = fakeBackend();
    render(<App backend={b} />);
    await screen.findByText(/ALG 0\.2\.0/);
    fireEvent.click(screen.getByRole("button", { name: "About" }));
    const box = screen.getByRole("region", { name: "About ALG" });
    expect(box).toHaveTextContent("ADS-B Log Generator 0.2.0 · web view 143.0.1");
    expect(box).toHaveTextContent("MIT or Apache-2.0");
    expect(box).toHaveTextContent("adsb.lol, made available under the Open Database License");
    expect(box).toHaveTextContent("© OpenStreetMap contributors");
    fireEvent.click(screen.getByRole("button", { name: "Third-party notices" }));
    expect(b.openAboutLink).toHaveBeenCalledWith("notices");
    fireEvent.click(screen.getByRole("button", { name: "Close about" }));
    expect(screen.queryByRole("region", { name: "About ALG" })).toBeNull();
  });

  it("says why a link did not open", async () => {
    const b = fakeBackend();
    b.openAboutLink.mockRejectedValueOnce("no browser");
    render(<App backend={b} />);
    fireEvent.click(screen.getByRole("button", { name: "About" }));
    fireEvent.click(screen.getByRole("button", { name: "Project page" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Could not open it: no browser");
  });
});
