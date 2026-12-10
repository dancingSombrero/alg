import { render, screen } from "@testing-library/react";
import App from "./App";

describe("App", () => {
  it("renders the header and ODbL attribution", () => {
    render(<App />);
    expect(screen.getByRole("heading", { name: "ALG" })).toBeInTheDocument();
    expect(screen.getByText(/ODbL 1\.0/)).toBeInTheDocument();
  });

  it("keeps Generate disabled until inputs exist", () => {
    render(<App />);
    expect(screen.getByRole("button", { name: "Generate" })).toBeDisabled();
  });

  it("shows the core as not connected outside Tauri", async () => {
    render(<App />);
    expect(await screen.findByText(/not connected/)).toBeInTheDocument();
  });
});
