import { useEffect, useMemo, useState } from 'react';

import type { LibrarySkill } from '../../../../core/src/messages.js';
import { Chip, Choices, Empty, Note, Page, RowWords, SearchBox, Tabs } from '../components/ui.js';
import { ClaudeRolesPage } from './ClaudeRolesPage.js';
import { libraryStore } from './libraryClient.js';
import { useLibraryState } from './libraryStore.js';

type SkillFilter =
  | 'all'
  | 'omp'
  | 'claude'
  | 'agents'
  | 'agy'
  | 'single'
  | 'different'
  | 'claude-on'
  | 'claude-name'
  | 'claude-off';

const FILTERS: { id: SkillFilter; label: string }[] = [
  { id: 'all', label: 'Tất cả' },
  { id: 'omp', label: 'OMP dùng' },
  { id: 'claude', label: 'Claude' },
  { id: 'agents', label: 'Nguồn .agents' },
  { id: 'agy', label: 'agy' },
  { id: 'single', label: 'Chỉ có ở 1 nơi' },
  { id: 'different', label: 'Khác nhau giữa các bản' },
  { id: 'claude-on', label: 'Claude: bật' },
  { id: 'claude-name', label: 'Claude: chỉ tên' },
  { id: 'claude-off', label: 'Claude: ẩn' },
];

const TABS: { id: 'skills' | 'roles'; label: string }[] = [
  { id: 'skills', label: 'Skill' },
  { id: 'roles', label: 'Role Claude' },
];

function matchesSkillFilter(skill: LibrarySkill, filter: SkillFilter): boolean {
  switch (filter) {
    case 'omp':
      return skill.tools.includes('omp');
    case 'claude':
      return skill.tools.includes('claude');
    case 'agents':
      return skill.sources?.some((source) => source.tool === 'agents') ?? false;
    case 'agy':
      return skill.tools.includes('agy');
    case 'single':
      return skill.tools.length === 1;
    case 'different':
      return skill.hasContentDifferences === true;
    case 'claude-on':
      return skill.tools.includes('claude') && skill.claudeMode === 'on';
    case 'claude-name':
      return skill.tools.includes('claude') && skill.claudeMode === 'name-only';
    case 'claude-off':
      return skill.tools.includes('claude') && skill.claudeMode === 'off';
    default:
      return true;
  }
}

export function SkillsPage() {
  const state = useLibraryState(libraryStore);
  const [query, setQuery] = useState('');
  const [filter, setFilter] = useState<SkillFilter>('all');
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [selectedSourceId, setSelectedSourceId] = useState<string | null>(null);
  const [activeTab, setActiveTab] = useState<'skills' | 'roles'>('skills');
  useEffect(() => {
    libraryStore.requestSnapshot('skills');
  }, []);
  const skills = useMemo(() => state.skills?.skills ?? [], [state.skills]);
  const filteredSkills = useMemo(
    () =>
      skills.filter((skill) => {
        const search = query.trim().toLocaleLowerCase();
        if (
          search &&
          !`${skill.name} ${skill.description} ${skill.plugin ?? ''}`
            .toLocaleLowerCase()
            .includes(search)
        )
          return false;
        return matchesSkillFilter(skill, filter);
      }),
    [filter, query, skills],
  );
  const selectedSkill = skills.find((skill) => skill.id === selectedId);
  const currentSourceId = selectedSkill?.sources?.some((source) => source.id === selectedSourceId)
    ? selectedSourceId
    : selectedSkill?.preferredSourceId;
  const previewKey = selectedId ? `${selectedId}:${currentSourceId ?? ''}` : undefined;
  const preview = previewKey ? state.previews[previewKey] : undefined;
  const pending = Object.values(state.pending).some(
    (request) => request.type === 'librarySnapshotRequest' && request.section === 'skills',
  );
  const filters = FILTERS.map((item) => ({
    ...item,
    count: skills.filter((skill) => matchesSkillFilter(skill, item.id)).length,
  }));
  const selectSkill = (skill: LibrarySkill): void => {
    setSelectedId(skill.id);
    setSelectedSourceId(skill.preferredSourceId ?? null);
    const key = `${skill.id}:${skill.preferredSourceId ?? ''}`;
    if (!state.previews[key]) libraryStore.previewSkill(skill.id, skill.preferredSourceId);
  };

  return (
    <Page
      title="Kho skill"
      actions={
        activeTab === 'skills' && <SearchBox label="Tìm skill" value={query} onValue={setQuery} />
      }
    >
      <div className="self-start">
        <Tabs
          label="Kho skill và role Claude"
          items={TABS}
          active={activeTab}
          onPick={setActiveTab}
        />
      </div>
      {activeTab === 'roles' ? (
        <ClaudeRolesPage />
      ) : (
        <>
          <Choices label="Bộ lọc" items={filters} active={filter} onPick={setFilter} />
          {pending && skills.length === 0 && <Note>Đang quét kho skill…</Note>}
          {!pending && !state.errors.skills && skills.length === 0 && (
            <Empty title="Chưa có skill để hiển thị" />
          )}
          {skills.length > 0 && (
            <div className="grid grid-cols-1 items-start gap-3 lg:grid-cols-[minmax(0,1fr)_minmax(0,0.9fr)]">
              <div className="ui-group">
                {filteredSkills.length === 0 ? (
                  <Empty title="Không tìm thấy skill" hint="Đổi từ khóa hoặc bộ lọc." />
                ) : (
                  <ul className="ui-list">
                    {filteredSkills.map((skill) => (
                      <li key={skill.id}>
                        <SkillRow
                          skill={skill}
                          selected={selectedId === skill.id}
                          onSelect={() => selectSkill(skill)}
                        />
                      </li>
                    ))}
                  </ul>
                )}
              </div>
              <section className="ui-group min-h-96" aria-label="Xem trước skill">
                {selectedSkill ? (
                  <>
                    <header className="ui-group-head flex-wrap">
                      <h2 className="ui-group-title basis-40">
                        <span className="min-w-0 truncate">{skillTitle(selectedSkill)}</span>
                      </h2>
                      {(selectedSkill.sources?.length ?? 0) > 1 && (
                        <select
                          aria-label="Chọn bản nguồn skill"
                          title="Bản nguồn"
                          className="ui-input max-w-full sm:max-w-64"
                          value={currentSourceId ?? ''}
                          onChange={(event) => {
                            const sourceId = event.currentTarget.value;
                            setSelectedSourceId(sourceId);
                            if (!state.previews[`${selectedSkill.id}:${sourceId}`]) {
                              libraryStore.previewSkill(selectedSkill.id, sourceId);
                            }
                          }}
                        >
                          {selectedSkill.sources?.map((source) => (
                            <option key={source.id} value={source.id}>
                              {source.location}
                              {source.ignored ? ' (OMP bỏ qua)' : ''}
                              {', '}
                              {source.lineCount} dòng
                            </option>
                          ))}
                        </select>
                      )}
                    </header>
                    {state.errors[`skill:${selectedSkill.id}`] && (
                      <Note tone="bad">{state.errors[`skill:${selectedSkill.id}`]}</Note>
                    )}
                    {!preview ? (
                      <Note>Đang tải bản xem trước…</Note>
                    ) : (
                      <>
                        {preview.truncated && (
                          <Note tone="warn">Nội dung đã được cắt ở giới hạn 64 KB.</Note>
                        )}
                        <pre className="ui-code max-h-[32rem] break-words whitespace-pre-wrap">
                          {preview.content}
                        </pre>
                      </>
                    )}
                  </>
                ) : (
                  <Empty title="Chọn một skill" />
                )}
              </section>
            </div>
          )}
        </>
      )}
    </Page>
  );
}

function skillTitle(skill: LibrarySkill): string {
  return skill.plugin ? `${skill.plugin}:${skill.name}` : skill.name;
}

function SkillRow({
  skill,
  selected,
  onSelect,
}: {
  skill: LibrarySkill;
  selected: boolean;
  onSelect: () => void;
}) {
  const ignored = skill.sources?.filter((source) => source.ignored) ?? [];
  const preferred =
    skill.sources?.find((source) => source.id === skill.preferredSourceId)?.location ??
    skill.preferredSource;
  return (
    <button
      type="button"
      onClick={onSelect}
      aria-pressed={selected}
      className="ui-row flex-wrap [&>.ui-words]:basis-48"
    >
      <RowWords name={skillTitle(skill)} meta={skill.description || 'Chưa có mô tả.'} />
      <span className="flex max-w-full min-w-0 flex-wrap justify-end gap-1">
        {skill.tools.map((tool) => (
          <Chip key={tool}>{tool === 'omp' ? 'OMP dùng' : tool}</Chip>
        ))}
        {skill.preferredSource && (
          <Chip title={`Nguồn ưu tiên: ${preferred}`}>Nguồn ưu tiên: {preferred}</Chip>
        )}
        {skill.tools.includes('claude') && <Chip>Claude: {skill.claudeMode}</Chip>}
        {skill.hasContentDifferences && <Chip tone="warn">Khác nhau giữa các bản</Chip>}
        {ignored.length > 0 && (
          <Chip title={ignored.map((source) => source.location).join(', ')}>
            OMP bỏ qua bản: {ignored.map((source) => source.location).join(', ')}
          </Chip>
        )}
        {ignored.length === 0 && skill.ignoredTools?.includes('omp') && <Chip>OMP bỏ qua</Chip>}
      </span>
    </button>
  );
}
