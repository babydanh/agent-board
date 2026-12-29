/** Settings: whether the programs are ready, what a new session starts from, the app's switches. */

import { useEffect, useState } from 'react';

import type { OrchestraDefaults, OrchestraEngineInfo } from '../../../../core/src/orchestra.js';
import type { OrchestraClient } from '../../orchestra/client.js';
import { useTopic } from '../../orchestra/hooks.js';
import { Dialog } from './Dialog.js';
import { HOME_NAME } from './machines.js';
import { allowNotices } from './news.js';
import { CLAUDE_MODELS } from './newSessionForm.js';
import { useRoute } from './route.js';
import { RouteProvider } from './routeContext.js';
import { Seg, Toggle } from './Seg.js';
import { engineWords } from './signIn.js';
import { savedOrOn, whereOptions } from './where.js';

interface Props {
  client: OrchestraClient;
  /** The folder of the Project at hand, whose origin is asked. */
  folder: string | null;
  notify: boolean;
  onNotify: (on: boolean) => void;
  onClose: () => void;
}

/** The saved defaults, written back on every change. */
function useDefaults(client: OrchestraClient) {
  const [state, setState] = useState<{ defaults?: OrchestraDefaults; error: string }>({
    error: '',
  });
  useEffect(() => {
    void client.request('defaults.read', {}).then((result) => {
      setState(result.ok ? { defaults: result.data, error: '' } : { error: result.message });
    });
  }, [client]);
  const change = async (next: OrchestraDefaults) => {
    const before = state.defaults;
    setState({ defaults: next, error: '' });
    const result = await client.request('defaults.write', next);
    if (!result.ok) setState({ defaults: before, error: result.message });
  };
  return { ...state, change };
}

interface Check {
  name: string;
  ok: boolean;
  words: string;
}

const MACHINE_WORDS = {
  awake: 'đang thức',
  asleep: 'đang ngủ, gọi mới dậy',
  unknown: 'chưa rõ',
} as const;

/** The programs, the origin of the Project at hand, and each machine: ready or not. */
function useChecks(client: OrchestraClient, folder: string | null): Check[] | undefined {
  const [engines, setEngines] = useState<OrchestraEngineInfo[]>();
  const [github, setGithub] = useState<boolean>();
  const { data } = useTopic('machines', {});
  useEffect(() => {
    void client.request('engines.list', {}).then((result) => {
      setEngines(result.ok ? result.data.engines : []);
    });
    if (folder !== null)
      void client.request('route.ready', { folder }).then((result) => {
        setGithub(result.ok && result.data.github);
      });
  }, [client, folder]);
  if (engines === undefined) return undefined;
  return [
    ...engines.map((engine) => ({
      name: engine.name,
      ok: engine.installed && !engine.signedOut,
      words: engineWords(engine),
    })),
    ...(folder === null
      ? []
      : [
          {
            name: 'GitHub',
            ok: github === true,
            words:
              github === undefined ? 'đang thử…' : github ? 'kết nối được' : 'không kết nối được',
          },
        ]),
    ...(data?.machines ?? []).map((one) => ({
      name: one.machine,
      ok: one.state === 'awake',
      words: MACHINE_WORDS[one.state],
    })),
  ];
}

function Ready({ client, folder }: { client: OrchestraClient; folder: string | null }) {
  const checks = useChecks(client, folder);
  return (
    <section>
      <h3>Sẵn sàng</h3>
      {checks === undefined && <p>Đang kiểm tra…</p>}
      <ul className="cv-ready">
        {checks?.map((check) => (
          <li key={check.name} data-ready={check.ok}>
            <span>
              <b>{check.name}</b>
              <small>{check.words}</small>
            </span>
          </li>
        ))}
      </ul>
    </section>
  );
}

interface SessionProps {
  defaults: OrchestraDefaults;
  change: (next: OrchestraDefaults) => Promise<void>;
  machines: ReturnType<typeof savedOrOn>;
}

/** What a new session starts from. */
function Session({ defaults, change, machines }: SessionProps) {
  const engine = defaults.engine ?? 'claude';
  return (
    <section>
      <h3>Mặc định phiên mới</h3>
      <div className="cv-two">
        <div className="cv-field">
          Agent
          <Seg
            label="Agent"
            options={[
              { value: 'claude', label: 'Claude Code' },
              { value: 'omp', label: 'omp' },
            ]}
            value={engine}
            onChange={(value) => {
              // A model or account of the other program means nothing to this one.
              const { askPlan, fullRights, keepAwake, mode } = defaults;
              const next = value === 'omp' ? 'omp' : 'claude';
              if (next !== engine)
                void change({ askPlan, fullRights, keepAwake, mode, engine: next });
            }}
          />
        </div>
        {engine === 'claude' && (
          <div className="cv-field">
            Model
            <Seg
              label="Model"
              options={CLAUDE_MODELS}
              value={defaults.model ?? ''}
              onChange={(model) => void change({ ...defaults, model: model || undefined })}
            />
          </div>
        )}
      </div>
      <div className="cv-field">
        Chạy ở
        <Seg
          label="Chạy ở"
          options={whereOptions(machines)}
          value={defaults.mode ?? ''}
          onChange={(mode) => void change({ ...defaults, mode: mode || undefined })}
        />
      </div>
    </section>
  );
}

/** The server takes no more. */
const MAX_AT_ONCE = 3;
const MAX_CONDUCTORS_AT_ONCE = 8;
/** 0: only the load and the memory of the computer hold work back. */
const AT_ONCE = Array.from({ length: MAX_CONDUCTORS_AT_ONCE + 1 }, (_, count) => ({
  count,
  words: count === 0 ? 'Không giới hạn (theo sức máy)' : String(count),
}));
const MAX_FREE_GB = 64;

interface StepperProps {
  name: string;
  /** Where the number counts, as the buttons say it. */
  on?: string;
  value: number;
  min: number;
  max: number;
  change: (value: number) => void;
}

function Stepper({ name, on = name, value, min, max, change }: StepperProps) {
  return (
    <div className="cv-row">
      <span>
        <b>{name}</b>
      </span>
      <button
        type="button"
        aria-label={`Bớt trên ${on}`}
        disabled={value <= min}
        onClick={() => change(value - 1)}
      >
        −
      </button>
      <output>{value}</output>
      <button
        type="button"
        aria-label={`Thêm trên ${on}`}
        disabled={value >= max}
        onClick={() => change(value + 1)}
      >
        +
      </button>
    </div>
  );
}

/** Children at once on each machine. */
function Limits() {
  const route = useRoute();
  if (route === null) return null;
  return (
    <section>
      <h3>Số con cùng lúc</h3>
      {route.slots.map((slot) => (
        <Stepper
          key={slot.machine}
          name={slot.machine || HOME_NAME}
          value={slot.limit}
          min={1}
          max={MAX_AT_ONCE}
          change={(limit) => route.flip({ ...slot, limit })}
        />
      ))}
    </section>
  );
}

/** Workers at once and the memory to keep free. Last, being what the mock-up does not have. */
export function Light() {
  const route = useRoute();
  if (!route?.limits) return null;
  const { limits, keep } = route;
  return (
    <section>
      <h3>Giữ máy nhà nhẹ</h3>
      <div className="cv-row">
        <span>
          <b>Thợ cùng lúc</b>
        </span>
        <select
          aria-label="Thợ cùng lúc"
          value={limits.conductors}
          onChange={(event) => keep({ ...limits, conductors: Number(event.target.value) })}
        >
          {AT_ONCE.map(({ count, words }) => (
            <option key={count} value={count}>
              {words}
            </option>
          ))}
        </select>
      </div>
      <Stepper
        name="RAM trống tối thiểu (GB)"
        on="RAM trống"
        value={limits.freeGb}
        min={0}
        max={MAX_FREE_GB}
        change={(freeGb) => keep({ ...limits, freeGb })}
      />
    </section>
  );
}

/** What asks also with full rights on. */
const STILL_ASKS =
  'Lệnh nào cũng chạy ngay. Vẫn hỏi: đẩy lên nhánh chung, gộp trên GitHub, deploy, publish, đọc file bí mật.';

export function Switches({
  defaults,
  change,
  notify,
  onNotify,
}: Omit<SessionProps, 'machines'> & Pick<Props, 'notify' | 'onNotify'>) {
  const [refused, setRefused] = useState(false);
  const tell = async (on: boolean) => {
    const allowed = on && (await allowNotices());
    setRefused(on && !allowed);
    onNotify(allowed);
  };
  return (
    <section>
      <Toggle
        label="Hỏi trước khi chạy kế hoạch"
        on={defaults.askPlan}
        onChange={(askPlan) => void change({ ...defaults, askPlan })}
      />
      <Toggle
        label="Toàn quyền"
        note={STILL_ASKS}
        on={defaults.fullRights ?? true}
        onChange={(fullRights) => void change({ ...defaults, fullRights })}
      />
      <Toggle label="Báo khi xong hoặc hỏng" on={notify} onChange={(on) => void tell(on)} />
      <Toggle
        label="Giữ máy thức khi còn chạy"
        on={defaults.keepAwake}
        onChange={(keepAwake) => void change({ ...defaults, keepAwake })}
      />
      {refused && (
        <p className="cv-error" role="alert">
          Trình duyệt đang chặn thông báo của trang này.
        </p>
      )}
    </section>
  );
}

function Body({ client, folder, notify, onNotify }: Props) {
  const { defaults, error, change } = useDefaults(client);
  const slots = useRoute()?.slots ?? [];
  const machines = savedOrOn(slots, defaults?.mode);
  return (
    <>
      <Ready client={client} folder={folder} />
      {defaults && <Session defaults={defaults} change={change} machines={machines} />}
      <Limits />
      {defaults && (
        <Switches defaults={defaults} change={change} notify={notify} onNotify={onNotify} />
      )}
      <Light />
      {error && (
        <p className="cv-error" role="alert">
          {error}
        </p>
      )}
    </>
  );
}

export function Settings(props: Props) {
  return (
    <Dialog client={props.client} title="Cài đặt" onClose={props.onClose}>
      <RouteProvider client={props.client}>
        <Body {...props} />
      </RouteProvider>
    </Dialog>
  );
}
