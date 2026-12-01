import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { Ring } from "./ring/Ring";
import "./ring.css";

createRoot(document.getElementById("root") as HTMLElement).render(
  <StrictMode>
    <Ring />
  </StrictMode>,
);
