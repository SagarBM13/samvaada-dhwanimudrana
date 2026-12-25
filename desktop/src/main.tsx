import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { getCurrentWindow } from "@tauri-apps/api/window";
import "./index.css";
import App from "./App";
import { NubApp } from "./nub/NubApp";

const root = document.getElementById("root");
if (!root) throw new Error("No #root element");

const isNub = getCurrentWindow().label === "nub";
if (isNub) document.documentElement.classList.add("nub-window");

createRoot(root).render(
  <StrictMode>{isNub ? <NubApp /> : <App />}</StrictMode>,
);
