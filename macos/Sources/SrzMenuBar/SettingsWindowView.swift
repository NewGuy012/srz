import AppKit
import SrzAppCore
import SwiftUI

struct SettingsWindowView: View {
    @Bindable var state: AppState

    var body: some View {
        VStack(spacing: 0) {
            Form {
                Section("Backend") {
                    TextField(
                        "Endpoint",
                        text: $state.endpointOverride,
                        prompt: Text(state.configSnapshot?.baseUrl ?? "http://localhost:9931/v1")
                    )

                    if let profiles = state.configSnapshot?.profiles, !profiles.isEmpty {
                        Picker("Profile", selection: $state.profileOverride) {
                            Text("Default").tag("")
                            ForEach(profiles, id: \.self) { profile in
                                Text(profile).tag(profile)
                            }
                        }
                        .pickerStyle(.menu)
                    }

                    Picker("Default Style", selection: $state.styleOverride) {
                        Text("Config (\(state.configSnapshot?.style.capitalized ?? "Concise"))").tag("")
                        ForEach(state.availableStyles, id: \.self) { style in
                            Text(style.capitalized).tag(style)
                        }
                    }
                    .pickerStyle(.menu)

                    TextField(
                        "Language",
                        text: $state.langOverride,
                        prompt: Text("Auto (optional)")
                    )

                    LabeledContent("Status") {
                        HStack(spacing: 8) {
                            statusIndicator
                            Button("Test & Reconnect") {
                                Task {
                                    await state.loadConfig()
                                    await state.refreshBackend()
                                }
                            }
                            .controlSize(.small)
                        }
                    }
                }

                Section("Shortcut") {
                    Toggle("Global Hotkey", isOn: $state.hotkeyEnabled)
                        .toggleStyle(.switch)

                    Picker("Key Combination", selection: $state.hotkeyPreset) {
                        ForEach(HotKeyPreset.allCases) { preset in
                            Text(preset.displayTitle).tag(preset)
                        }
                    }
                    .pickerStyle(.menu)
                    .disabled(!state.hotkeyEnabled)
                }

                Section("CLI & Diagnostics") {
                    LabeledContent("Custom Binary") {
                        HStack(spacing: 6) {
                            TextField("", text: $state.customSrzPath, prompt: Text("Automatic"))
                                .labelsHidden()
                                .textFieldStyle(.roundedBorder)
                                .onSubmit { state.refreshBinaryInfo() }
                            Button("Browse…") {
                                state.chooseCustomBinary()
                            }
                            .controlSize(.small)
                        }
                    }

                    LabeledContent("Engine") {
                        HStack(spacing: 6) {
                            Text(state.srzVersion ?? "Not found")
                                .font(.system(size: 12, design: .monospaced))
                                .foregroundStyle(state.srzVersion == nil ? .red : .secondary)
                            if let src = state.srzBinarySource {
                                Text(src.displayName)
                                    .font(.system(size: 10.5, weight: .medium))
                                    .foregroundStyle(.secondary)
                                    .padding(.horizontal, 7)
                                    .padding(.vertical, 2)
                                    .background(Color.primary.opacity(0.08), in: Capsule())
                            }
                        }
                    }

                    LabeledContent("Tools") {
                        HStack(spacing: 6) {
                            Button(state.isRunningDoctor ? "Checking…" : "Run Doctor") {
                                state.refreshBinaryInfo()
                                Task { await state.runDoctor() }
                            }
                            .controlSize(.small)
                            .disabled(state.isRunningDoctor)

                            Button(state.configSnapshot?.configExists == true ? "Open config.toml" : "Init Config") {
                                state.openOrInitConfig()
                            }
                            .controlSize(.small)

                            Button("Dashboard") {
                                state.openDashboard()
                            }
                            .controlSize(.small)
                        }
                    }

                    if let report = state.doctorReport {
                        VStack(alignment: .leading, spacing: 5) {
                            doctorRow(
                                ok: report.llm.reachable,
                                label: "LLM",
                                detail: report.llm.capabilities.map {
                                    "\($0.backendKind) · \(SrzFormat.contextBadge($0.nCtx)) ctx"
                                } ?? report.llm.endpoint
                            )
                            doctorRow(
                                ok: true,
                                label: "Hardware",
                                detail: "\(report.hardware.device) · \(String(format: "%.0f GB", report.hardware.totalMemoryGb)) (rec \(report.hardware.recommendedContextDisplay))"
                            )
                            doctorRow(
                                ok: report.database.healthy,
                                label: "Database",
                                detail: "\(report.database.totalSummaries) summaries"
                            )
                        }
                        .padding(.vertical, 2)
                    }

                    if let notice = state.statusNotice {
                        Text(notice)
                            .font(.caption)
                            .foregroundStyle(.red)
                    }
                }
            }
            .formStyle(.grouped)

            Divider().opacity(0.5)

            HStack {
                Text("srz.app\(state.srzVersion.map { " · \($0)" } ?? "")")
                    .font(.caption)
                    .foregroundStyle(.tertiary)
                Spacer()
                Button("Quit srz") {
                    NSApplication.shared.terminate(nil)
                }
                .controlSize(.small)
            }
            .padding(.horizontal, 18)
            .padding(.vertical, 10)
        }
        .frame(width: 480)
        .fixedSize(horizontal: false, vertical: true)
    }

    @ViewBuilder
    private var statusIndicator: some View {
        switch state.serverState {
        case .checking:
            HStack(spacing: 5) {
                Circle().fill(.orange).frame(width: 6.5, height: 6.5)
                Text("Checking…").font(.caption).foregroundStyle(.secondary)
            }
        case .connected(let models, _):
            HStack(spacing: 5) {
                Circle().fill(.green).frame(width: 6.5, height: 6.5)
                Text("\(models.count) model\(models.count == 1 ? "" : "s")")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
        case .unreachable:
            HStack(spacing: 5) {
                Circle().fill(.red).frame(width: 6.5, height: 6.5)
                Text("Offline").font(.caption).foregroundStyle(.red)
            }
        }
    }

    private func doctorRow(ok: Bool, label: String, detail: String) -> some View {
        HStack(spacing: 7) {
            Circle()
                .fill(ok ? Color.green : Color.red)
                .frame(width: 6.5, height: 6.5)
            Text(label)
                .font(.system(size: 11.5, weight: .medium))
                .frame(width: 60, alignment: .leading)
            Text(detail)
                .font(.system(size: 11.5))
                .foregroundStyle(.secondary)
                .lineLimit(1)
                .truncationMode(.middle)
        }
    }
}
