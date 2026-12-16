# Husky Nomadic RGB

Controla a iluminação do teclado **Husky Nomadic** (Dareu TK51G / EK75 · `260D:0101`) no Windows.

![janela do app](docs/preview.png)

## Como abrir

Requisitos: Windows 10 ou 11, 64 bits. Não precisa instalar nada (nem Visual C++ Redistributable).

1. Baixe o **`nomadic-rgb.exe`** na página de [Releases](../../releases/latest).
2. Conecte o teclado **no cabo USB** — sem cabo ele não aceita configuração.
3. Dê dois cliques em **`nomadic-rgb.exe`**.
4. Se o Windows mostrar "O Windows protegeu o seu PC": **Mais informações → Executar assim mesmo**
   (o exe não tem assinatura digital, só isso).

O app tenta primeiro DirectX 12 e, se não der, OpenGL. Se nenhum dos dois abrir, uma janela de erro
mostra o motivo e grava os detalhes em `%APPDATA%\nomadic-rgb\error.log`.

Não instala nada, não fica em segundo plano. A cor fica **gravada no teclado**: pode fechar o app que
ela continua.

## Como mudar as configurações

1. **Zona** — na coluna da esquerda, clique em *Matriz de teclas* ou *Barra lateral*.
2. **Efeito** — clique num dos quadros (`Onda`, `Estático`, `Arco-íris`…). Essa lista vem do próprio
   teclado e muda de uma zona para a outra.
3. **Cor** — clique no quadradinho colorido e escolha. `+ cor` adiciona até 5 cores; clique numa bolinha
   para remover. Se aparecer **RGB**, o efeito usa o arco-íris do firmware.
4. **Brilho** — arraste a barra (0 a 255).
5. **Velocidade** — `lenta` / `normal` / `rápida` (só vale em efeito animado).
6. **Desligar** — apaga a zona.

Cada clique já grava no teclado; a mensagem no fim do painel diz *gravado no teclado*.

### Perfis

- Escreva um nome e clique em **Salvar** para guardar o visual atual.
- **▸** aplica o perfil, **×** exclui, e o seletor no topo escolhe qual é o ativo.
- **Reaplicar perfil ao conectar** devolve esse visual quando o teclado é plugado de novo.

### Modo automático

Monte uma regra embaixo: nome, dias da semana, hora de início e fim, e o perfil. O app troca sozinho
dentro desse horário (ex.: *Trabalho* das 08:00 às 18:00, *Gamer* no resto).

### Linha de comando (opcional)

```bash
nomadic-rgb info
nomadic-rgb set 1 onda --speed 3 --brightness 200
nomadic-rgb set 1 estatico --color ff0000
nomadic-rgb bright 4 90
nomadic-rgb off 4
nomadic-rgb save Trabalho
nomadic-rgb apply Gamer
```

Efeitos aceitam id (`5`) ou nome (`onda`, `arco-iris`, `estatico`).

## Onde ficam as configurações

`%APPDATA%\nomadic-rgb\` (`profiles.json` e `settings.json`).

## Cabo, receptor 2.4 GHz e Bluetooth

| Conexão | O que o app consegue |
|---|---|
| **Cabo USB** | leitura e gravação completas; o app relê o teclado depois de cada mudança |
| **Receptor 2.4 GHz** | o receptor aceita os pacotes e **não responde leitura**, então o app grava sem confirmação (aparece um aviso amarelo na janela) |
| **Bluetooth** | mesmo caminho do receptor (report id 7); se a firmware responder leitura, funciona completo — se não, cai no modo sem confirmação |

Medição feita neste teclado, para não haver promessa vazia: pelo receptor, o app varreu 16 combinações
(report id 0 e 7 × TargetId 0 e 1 × profile 0 e 1 × zona 1 e 4) — **nenhuma devolveu resposta** aos
comandos de iluminação, enquanto as classes de dispositivo, teste e info respondem normalmente. Ou seja:
o link funciona, a *firmware* é que não expõe a configuração de RGB por wireless. O app envia do mesmo
jeito (o transporte aceita) e avisa que não há confirmação.

Para inspecionar o seu caso: `cargo run --example probe` lista as interfaces HID do teclado, mostra qual
`report id`/`TargetId` responde e permite varrer comandos (`--sweep`, `--light`, `--write`).

## Testes feitos com o teclado na mão

Medições reais neste aparelho, para não haver promessa vazia:

- **Leitura de efeito**: 52 combinações (report id 0–12 × TargetId 0–3, com `0x82`) pelo receptor
  2.4 GHz — **nenhuma resposta**. As classes de dispositivo/teste/info respondem, então o link
  funciona; a classe de iluminação é que não responde.
- **Escrita** (`cargo run --example wireless`): 18 combinações de transporte × report id × target.
  Só o *feature report* da interface de 65 bytes é aceito pelo Windows (`SetFeature` devolve ok);
  `SetOutputReport` e `WriteFile` são recusados pela API. Ou seja: existe **um** caminho, o mesmo do cabo.
- Pelo cabo USB, escrita e releitura funcionam: o app confere o que ficou gravado.

Conclusão: **pelo receptor 2.4 GHz o app envia, mas o teclado não confirma e não aplica** o RGB —
por isso a janela mostra o aviso amarelo e não trata o envio como sucesso.

## Limites

- Na **barra lateral**, o efeito *Estático* ignora a cor escolhida: a firmware desenha um padrão fixo de
  16 cores. Para escolher a cor dessa zona, use *Respiração*.
- **Cor por tecla** não existe no protocolo público do teclado — o controle é por zona.
- **Direção** é gravada, mas nesta firmware não muda o sentido da Onda.

## Compilar

```bash
cargo build --release     # target/release/nomadic-rgb.exe
cargo test
```

Protocolo HID documentado por [open-ek75](https://github.com/mateusands/open-ek75). Licença MIT.
