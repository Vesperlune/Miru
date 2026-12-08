import { Show, createEffect, createSignal, onCleanup } from "solid-js";
import miruBodyImg from "../assets/miru-peek-body.webp";
import miruSparksImg from "../assets/miru-peek-sparks.webp";
import type { ActiveMode } from "./SearchInput";

interface MiruCompanionProps {
  showMascot: boolean;
  showBubble: boolean;
  isTyping: boolean;
  mode: ActiveMode;
  hotkey: string;
}

export function MiruCompanion(props: MiruCompanionProps) {
  const [greetingIdx, setGreetingIdx] = createSignal(0);
  const [hopping, setHopping] = createSignal(false);
  const [pokeReveal, setPokeReveal] = createSignal(false);
  let hopTimer: number | undefined;
  let pokeRevealTimer: number | undefined;

  const clearPokeRevealTimer = () => {
    if (pokeRevealTimer !== undefined) {
      window.clearTimeout(pokeRevealTimer);
      pokeRevealTimer = undefined;
    }
  };

  onCleanup(() => {
    if (hopTimer !== undefined) {
      window.clearTimeout(hopTimer);
    }
    clearPokeRevealTimer();
  });

  createEffect(() => {
    const _mode = props.mode;
    void _mode;
    setGreetingIdx(0);
    clearPokeRevealTimer();
    setPokeReveal(false);
  });

  createEffect(() => {
    const _typing = props.isTyping;
    void _typing;
    clearPokeRevealTimer();
    setPokeReveal(false);
  });

  const greetings = () => {
    if (props.mode === "files") {
      return [
        "想找哪个文件呀？支持 *.pdf 哦",
        "试试 dm:today 查今天改过的文件～",
        "按 Tab 或退格就能回应用搜索！",
        "Ctrl + C 可快速复制完整路径哦",
        "Ctrl + 回车 可在资源管理器定位",
        "今天也要顺顺利利哦～",
        "工作辛苦啦，记得喝口水～",
        "点我就能换一句悄悄话哦",
        "嘿咻～我一直在这里陪着你",
      ];
    }
    return [
      "想找点什么呀？",
      "今天也要顺顺利利哦～",
      "按 Tab 可以秒搜全盘文件！",
      "工作辛苦啦，记得喝口水～",
      "点我就能换一句悄悄话哦",
      "Ctrl + 回车 可以打开所在目录",
      "Ctrl + Shift + 回车 可管理员启动",
      `随时按 ${props.hotkey} 唤出我！`,
      "嘿咻～我一直在这里陪着你",
    ];
  };

  const currentGreeting = () => {
    const list = greetings();
    return list[greetingIdx() % list.length];
  };

  const bubbleVisible = () => props.showBubble && (!props.isTyping || pokeReveal());

  const handlePoke = (e: MouseEvent) => {
    e.stopPropagation();
    const list = greetings();
    setGreetingIdx((i) => (i + 1) % list.length);

    setHopping(false);
    requestAnimationFrame(() => {
      setHopping(true);
    });
    if (hopTimer !== undefined) {
      window.clearTimeout(hopTimer);
    }
    hopTimer = window.setTimeout(() => {
      setHopping(false);
      hopTimer = undefined;
    }, 460);

    clearPokeRevealTimer();
    if (props.isTyping) {
      setPokeReveal(true);
      pokeRevealTimer = window.setTimeout(() => {
        setPokeReveal(false);
        pokeRevealTimer = undefined;
      }, 3500);
    }
  };

  return (
    <Show when={props.showMascot}>
      <div class="miru-companion">
        <button
          type="button"
          class="miru-bubble"
          hidden={!bubbleVisible()}
          tabIndex={-1}
          title="点击切换下一句"
          onClick={handlePoke}
        >
          {currentGreeting()}
        </button>

        <div class="miru-peek-box">
          <button
            type="button"
            class="miru-peek-sprite"
            data-hop={hopping() ? "true" : "false"}
            tabIndex={-1}
            aria-label="Miru 伴侣（点击切换对话）"
            onClick={handlePoke}
          >
            <img
              src={miruBodyImg}
              alt=""
              width={420}
              height={253}
              decoding="async"
              draggable={false}
              class="miru-layer-body"
            />
            <img
              src={miruSparksImg}
              alt=""
              width={420}
              height={253}
              decoding="async"
              draggable={false}
              class="miru-layer-sparks"
            />
          </button>
        </div>
      </div>
    </Show>
  );
}
