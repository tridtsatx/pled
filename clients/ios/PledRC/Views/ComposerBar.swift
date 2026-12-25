import PhotosUI
import SwiftUI
import UniformTypeIdentifiers

struct ComposerBar: View {
    @EnvironmentObject private var store: RcStore
    @EnvironmentObject private var settings: AppSettingsStore
    @State private var selectedPhotoItem: PhotosPickerItem?
    @State private var showFileImporter = false
    @State private var showModelPicker = false

    private var canSend: Bool {
        let hasText = !store.composerText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        return (hasText || !store.queuedAttachments.isEmpty || !store.uploadedFiles.isEmpty)
            && !store.isUploading
            && store.connectionState.isConnected
    }

    var body: some View {
        VStack(spacing: 0) {
            VStack(spacing: 0) {
                if !store.uploadedFiles.isEmpty || store.isUploading {
                    attachmentStrip
                        .padding(.horizontal, 10)
                        .padding(.top, 8)
                }

                TextField("Message host...", text: $store.composerText, axis: .vertical)
                    .font(.subheadline)
                    .foregroundStyle(PledTheme.strong)
                    .lineLimit(1...6)
                    .padding(.horizontal, 12)
                    .padding(.top, 10)
                    .padding(.bottom, 6)

                footerRow
                    .padding(.horizontal, 8)
                    .padding(.bottom, 8)
            }
            .pledCard(fill: PledTheme.surface2, border: PledTheme.line, cornerRadius: PledRadii.md)
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
        }
        .background(PledTheme.background)
        .overlay(alignment: .top) {
            Divider().overlay(PledTheme.line)
        }
        .onChange(of: selectedPhotoItem) { _, item in
            guard let item else { return }
            selectedPhotoItem = nil
            Task { await handlePickedPhoto(item) }
        }
        .fileImporter(
            isPresented: $showFileImporter,
            allowedContentTypes: [.data],
            allowsMultipleSelection: false
        ) { result in
            Task { await handleImportedFile(result) }
        }
        .sheet(isPresented: $showModelPicker) {
            NavigationStack {
                ModelPickerSheet()
            }
            .environmentObject(store)
            .preferredColorScheme(settings.colorScheme)
            .tint(PledTheme.accent)
        }
    }

    private var footerRow: some View {
        HStack(spacing: 6) {
            Menu {
                Button {
                    showFileImporter = true
                } label: {
                    Label("Attach File", systemImage: "doc")
                }
                Button {
                    showModelPicker = true
                } label: {
                    Label("Select Model", systemImage: "cpu")
                }
            } label: {
                Image(systemName: "plus")
                    .font(.system(size: 13, weight: .medium))
                    .foregroundStyle(PledTheme.dim)
                    .frame(width: 26, height: 26)
                    .contentShape(Rectangle())
            }
            .accessibilityLabel("Attach or configure")

            PhotosPicker(
                selection: $selectedPhotoItem,
                matching: .images,
                photoLibrary: .shared()
            ) {
                Image(systemName: "photo")
                    .font(.system(size: 13))
                    .foregroundStyle(PledTheme.dim)
                    .frame(width: 26, height: 26)
                    .contentShape(Rectangle())
            }
            .accessibilityLabel("Attach photo")

            if let meta = store.activeSession {
                Menu {
                    ForEach(RcConstants.supportedModes, id: \.self) { mode in
                        Button {
                            Task { await store.setMode(mode) }
                        } label: {
                            HStack {
                                Text(mode.capitalized)
                                if meta.mode == mode {
                                    Image(systemName: "checkmark")
                                }
                            }
                        }
                    }
                } label: {
                    let isBypass = meta.mode.lowercased() == "bypass"
                    Image(systemName: modeIcon(meta.mode))
                        .font(.system(size: 12))
                        .foregroundStyle(isBypass ? PledTheme.red : PledTheme.dim)
                        .frame(width: 26, height: 26)
                        .background(isBypass ? PledTheme.redSoft : Color.clear)
                        .clipShape(RoundedRectangle(cornerRadius: PledRadii.sm, style: .continuous))
                        .overlay(
                            RoundedRectangle(cornerRadius: PledRadii.sm, style: .continuous)
                                .strokeBorder(isBypass ? PledTheme.red.opacity(0.45) : PledTheme.lineStrong, lineWidth: 1)
                        )
                }
                .accessibilityLabel("Mode \(meta.mode)")
            }

            Spacer(minLength: 4)

            if let meta = store.activeSession {
                Button {
                    showModelPicker = true
                } label: {
                    HStack(spacing: 5) {
                        ProviderBrandIcon(provider: meta.provider, size: 14, color: PledTheme.dim)
                        Text(meta.model.split(separator: "/").last.map(String.init) ?? meta.model)
                            .font(.caption2.weight(.semibold))
                            .foregroundStyle(PledTheme.foreground)
                            .lineLimit(1)
                            .truncationMode(.middle)
                    }
                    .padding(.horizontal, 5)
                    .frame(height: 24)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Model \(meta.model)")

                Menu {
                    ForEach(store.availableEfforts, id: \.self) { effort in
                        Button {
                            Task { await store.setEffort(effort) }
                        } label: {
                            HStack {
                                Text(effort.capitalized)
                                if meta.effort == effort {
                                    Image(systemName: "checkmark")
                                }
                            }
                        }
                    }
                } label: {
                    Text(meta.effort.capitalized)
                        .font(.caption2.weight(.semibold))
                        .foregroundStyle(PledTheme.dim)
                        .padding(.horizontal, 5)
                        .frame(height: 24)
                }
                .accessibilityLabel("Effort \(meta.effort)")
            }

            if store.turnActive {
                Button {
                    Task { await store.interrupt() }
                } label: {
                    Image(systemName: "stop.fill")
                        .font(.system(size: 11, weight: .bold))
                        .foregroundStyle(PledTheme.red)
                        .frame(width: 28, height: 26)
                        .background(PledTheme.redSoft)
                        .clipShape(RoundedRectangle(cornerRadius: PledRadii.sm, style: .continuous))
                        .overlay(
                            RoundedRectangle(cornerRadius: PledRadii.sm, style: .continuous)
                                .strokeBorder(PledTheme.red.opacity(0.4), lineWidth: 1)
                        )
                }
                .accessibilityLabel("Interrupt turn")
            } else {
                Button {
                    Task { await store.sendMessage() }
                } label: {
                    Image(systemName: "return")
                        .font(.system(size: 12, weight: .bold))
                        .foregroundStyle(canSend ? PledTheme.onAccent : PledTheme.faint)
                        .frame(width: 28, height: 26)
                        .background(canSend ? PledTheme.accent : PledTheme.surface)
                        .clipShape(RoundedRectangle(cornerRadius: PledRadii.sm, style: .continuous))
                        .overlay(
                            RoundedRectangle(cornerRadius: PledRadii.sm, style: .continuous)
                                .strokeBorder(canSend ? Color.clear : PledTheme.line, lineWidth: 1)
                        )
                }
                .disabled(!canSend)
                .accessibilityLabel("Send message")
            }
        }
    }

    private func modeIcon(_ mode: String) -> String {
        switch mode.lowercased() {
        case "auto":
            return "bolt"
        case "plan":
            return "eye"
        case "bypass":
            return "exclamationmark.triangle"
        default:
            return "wrench.and.screwdriver"
        }
    }

    private var attachmentStrip: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 6) {
                if store.isUploading {
                    HStack(spacing: 6) {
                        PledBrailleSpinner(color: PledTheme.accent, size: 11, live: true)
                        Text("Uploading...")
                            .font(.caption2)
                            .foregroundStyle(PledTheme.dim)
                    }
                    .padding(.horizontal, 8)
                    .padding(.vertical, 4)
                    .pledCard(fill: PledTheme.surface, border: PledTheme.line, cornerRadius: PledRadii.sm)
                }

                ForEach(store.uploadedFiles, id: \.hash) { file in
                    HStack(spacing: 5) {
                        Image(systemName: "paperclip")
                            .font(.caption2)
                            .foregroundStyle(PledTheme.dim)
                        Text(file.name)
                            .font(.caption2)
                            .foregroundStyle(PledTheme.strong)
                            .lineLimit(1)
                        Text(RcStore.formatByteCount(file.size))
                            .font(.caption2.monospaced())
                            .foregroundStyle(PledTheme.faint)
                        Button {
                            store.removeUploadedFile(hash: file.hash)
                        } label: {
                            Image(systemName: "xmark")
                                .font(.system(size: 9, weight: .semibold))
                                .foregroundStyle(PledTheme.dim)
                        }
                        .accessibilityLabel("Remove \(file.name)")
                    }
                    .padding(.horizontal, 7)
                    .padding(.vertical, 4)
                    .pledCard(fill: PledTheme.surface, border: PledTheme.line, cornerRadius: PledRadii.sm)
                }
            }
        }
    }

    private func handlePickedPhoto(_ item: PhotosPickerItem) async {
        do {
            guard let data = try await item.loadTransferable(type: Data.self) else {
                store.showError("Could not load image data from library.")
                return
            }
            let contentType = item.supportedContentTypes.first
            let mime = contentType?.preferredMIMEType ?? "image/jpeg"
            let ext = contentType?.preferredFilenameExtension ?? "jpg"
            let name = "photo-\(Int(Date().timeIntervalSince1970)).\(ext)"
            await store.uploadAndQueueFile(name: name, mime: mime, data: data)
        } catch {
            store.showError("Failed to read photo: \(error.localizedDescription)")
        }
    }

    private func handleImportedFile(_ result: Result<[URL], Error>) async {
        switch result {
        case let .failure(error):
            store.showError("File selection failed: \(error.localizedDescription)")
        case let .success(urls):
            guard let url = urls.first else { return }
            let accessed = url.startAccessingSecurityScopedResource()
            defer {
                if accessed {
                    url.stopAccessingSecurityScopedResource()
                }
            }
            do {
                let attributes = try FileManager.default.attributesOfItem(atPath: url.path)
                if let fileSize = attributes[.size] as? NSNumber,
                   fileSize.int64Value > Int64(RcConstants.maxUploadBytes)
                {
                    store.showError("File exceeds the \(RcStore.formatByteCount(UInt64(RcConstants.maxUploadBytes))) upload limit.")
                    return
                }
                let data = try Data(contentsOf: url, options: .mappedIfSafe)
                let mime = UTType(filenameExtension: url.pathExtension)?.preferredMIMEType ?? "application/octet-stream"
                await store.uploadAndQueueFile(name: url.lastPathComponent, mime: mime, data: data)
            } catch {
                store.showError("Failed to read file: \(error.localizedDescription)")
            }
        }
    }
}

private struct ModelPickerSheet: View {
    @EnvironmentObject private var store: RcStore
    @Environment(\.dismiss) private var dismiss

    @State private var query: String = ""
    @State private var selectedProvider: String? = nil

    private var providers: [String] {
        Array(Set(store.models.map(\.provider))).sorted()
    }

    private var filteredModels: [RcModelInfo] {
        let needle = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        return store.models.filter { model in
            let matchesProvider = selectedProvider == nil || model.provider == selectedProvider
            let matchesQuery = needle.isEmpty
                || model.displayName.lowercased().contains(needle)
                || model.model.lowercased().contains(needle)
                || model.provider.lowercased().contains(needle)
            return matchesProvider && matchesQuery
        }
    }

    var body: some View {
        VStack(spacing: 0) {
            if providers.count > 1 {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 6) {
                        filterChip(title: "All", provider: nil)
                        ForEach(providers, id: \.self) { provider in
                            filterChip(title: provider, provider: provider)
                        }
                    }
                    .padding(.horizontal, 14)
                    .padding(.vertical, 8)
                }
                Divider().overlay(PledTheme.line)
            }

            List {
                if filteredModels.isEmpty {
                    Text(store.models.isEmpty ? "No models reported by host." : "No matching models.")
                        .font(.caption)
                        .foregroundStyle(PledTheme.dim)
                        .listRowBackground(PledTheme.surface)
                } else {
                    ForEach(filteredModels, id: \.self) { model in
                        let isCurrent = store.activeSession?.provider == model.provider && store.activeSession?.model == model.model
                        Button {
                            Task {
                                await store.setModel(provider: model.provider, model: model.model)
                                dismiss()
                            }
                        } label: {
                            HStack(spacing: 10) {
                                ProviderBrandIcon(
                                    provider: model.provider,
                                    size: 16,
                                    color: isCurrent ? PledTheme.strong : PledTheme.dim
                                )
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(model.displayName)
                                        .font(.subheadline)
                                        .foregroundStyle(PledTheme.strong)
                                    Text("\(model.provider)/\(model.model)")
                                        .font(.caption2.monospaced())
                                        .foregroundStyle(PledTheme.dim)
                                }
                                Spacer()
                                if isCurrent {
                                    Image(systemName: "checkmark")
                                        .foregroundStyle(PledTheme.strong)
                                }
                            }
                        }
                        .disabled(!model.available)
                        .listRowBackground(isCurrent ? PledTheme.selected : PledTheme.surface)
                    }
                }
            }
            .listStyle(.plain)
            .scrollContentBackground(.hidden)
        }
        .background(PledTheme.background)
        .searchable(text: $query, prompt: "Search models or providers")
        .navigationTitle("Model")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarLeading) {
                Button {
                    Task { await store.refreshModels() }
                } label: {
                    Image(systemName: "arrow.clockwise")
                }
                .accessibilityLabel("Refresh models")
            }
            ToolbarItem(placement: .confirmationAction) {
                Button("Done") { dismiss() }
            }
        }
        .task {
            if store.models.isEmpty {
                await store.loadModels()
            }
        }
    }

    private func filterChip(title: String, provider: String?) -> some View {
        let selected = selectedProvider == provider
        return Button {
            selectedProvider = (selected && provider != nil) ? nil : provider
        } label: {
            HStack(spacing: 5) {
                if let provider {
                    ProviderBrandIcon(
                        provider: provider,
                        size: 12,
                        color: selected ? PledTheme.onAccent : PledTheme.dim
                    )
                }
                Text(title)
                    .font(.caption2.monospaced())
                    .foregroundStyle(selected ? PledTheme.onAccent : PledTheme.dim)
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 5)
            .background(selected ? PledTheme.accent : PledTheme.surface)
            .clipShape(RoundedRectangle(cornerRadius: PledRadii.sm, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: PledRadii.sm, style: .continuous)
                    .strokeBorder(selected ? PledTheme.accent : PledTheme.line, lineWidth: 1)
            )
        }
        .buttonStyle(.plain)
    }
}
