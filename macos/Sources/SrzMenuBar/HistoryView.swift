import SrzAppCore
import SwiftUI

struct HistoryView: View {
    @Bindable var state: AppState
    @State private var hoveredId: Int64?

    var body: some View {
        VStack(spacing: 8) {
            HStack(spacing: 6) {
                Image(systemName: "magnifyingglass")
                    .font(.system(size: 11.5))
                    .foregroundStyle(.tertiary)
                TextField("Search summaries…", text: $state.searchQuery)
                    .textFieldStyle(.plain)
                    .font(.system(size: 12.5))
                    .onChange(of: state.searchQuery) { _, _ in
                        state.scheduleSearch()
                    }
                if !state.searchQuery.isEmpty {
                    Button {
                        state.searchQuery = ""
                        state.searchResults = []
                    } label: {
                        Image(systemName: "xmark.circle.fill")
                            .font(.system(size: 11.5))
                            .foregroundStyle(.tertiary)
                    }
                    .buttonStyle(.plain)
                }
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 7)
            .srzGlass(in: Capsule())
            .padding(.horizontal, 12)

            if let err = state.historyError {
                Text(err)
                    .font(.caption)
                    .foregroundStyle(.red)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 14)
            }

            ScrollView {
                LazyVStack(spacing: 3) {
                    let query = state.searchQuery.trimmingCharacters(in: .whitespacesAndNewlines)
                    if !query.isEmpty {
                        if state.searchResults.isEmpty {
                            Text("No matches for \"\(query)\".")
                                .font(.system(size: 12))
                                .foregroundStyle(.secondary)
                                .padding(.vertical, 24)
                        } else {
                            ForEach(state.searchResults) { res in
                                row(
                                    id: res.id,
                                    title: res.title,
                                    targetType: res.targetType,
                                    subtitle: res.snippet,
                                    meta: SrzFormat.relativeDate(res.createdAt),
                                    tags: res.tags ?? []
                                )
                            }
                        }
                    } else if state.historyItems.isEmpty {
                        Text(state.isLoadingHistory ? "Loading history…" : "No summaries yet.")
                            .font(.system(size: 12))
                            .foregroundStyle(.secondary)
                            .padding(.vertical, 24)
                    } else {
                        ForEach(state.historyItems) { item in
                            let modelName = ModelInfo.formatDisplayName(item.model).name
                            row(
                                id: item.id,
                                title: item.title,
                                targetType: item.targetType,
                                subtitle: "\(modelName) · \(item.style.capitalized) · \(item.wordCount)w",
                                meta: SrzFormat.relativeDate(item.createdAt),
                                tags: item.tags ?? []
                            )
                        }
                    }
                }
                .padding(.horizontal, 10)
                .padding(.bottom, 12)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    private func row(
        id: Int64,
        title: String,
        targetType: String,
        subtitle: String,
        meta: String,
        tags: [String]
    ) -> some View {
        let hovered = hoveredId == id
        return HStack(alignment: .center, spacing: 9) {
            TargetIconTile(targetType: targetType, size: 26)

            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                    .font(.system(size: 12.5, weight: .medium))
                    .lineLimit(1)
                Text(subtitle)
                    .font(.system(size: 11))
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                HStack(spacing: 5) {
                    Text(meta)
                    ForEach(tags.prefix(3), id: \.self) { tag in
                        Text("#\(tag)")
                            .foregroundStyle(Color.accentColor)
                    }
                }
                .font(.system(size: 10))
                .foregroundStyle(.tertiary)
            }

            Spacer(minLength: 4)

            if hovered {
                HStack(spacing: 2) {
                    Button {
                        Task { await state.openHistoryItem(id: id, popOut: true) }
                    } label: {
                        Image(systemName: "arrow.up.left.and.arrow.down.right")
                            .font(.system(size: 10.5))
                    }
                    .buttonStyle(SrzSubtleIconButtonStyle(size: 24))
                    .help("Open in Reader window")

                    Button {
                        state.openHTMLView(id: id)
                    } label: {
                        Image(systemName: "safari")
                            .font(.system(size: 11))
                    }
                    .buttonStyle(SrzSubtleIconButtonStyle(size: 24))
                    .help("Open styled HTML view")
                }
            }
        }
        .padding(.horizontal, 7)
        .padding(.vertical, 6)
        .background(
            RoundedRectangle(cornerRadius: 9, style: .continuous)
                .fill(hovered ? Color.primary.opacity(0.06) : Color.clear)
        )
        .contentShape(Rectangle())
        .onHover { hoveredId = $0 ? id : (hoveredId == id ? nil : hoveredId) }
        .onTapGesture {
            Task { await state.openHistoryItem(id: id, popOut: false) }
        }
    }
}
