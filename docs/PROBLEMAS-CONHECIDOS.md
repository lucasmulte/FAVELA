# Problemas conhecidos

*[English version](KNOWN-ISSUES.md) · [Voltar ao início](../README.md)*

<!--conhecidos-->
Lista da versão **0.6.26**. Se você vir outro defeito, use **Reportar problema** no lançador.

## Imagem

- **Iluminação global em Ultra segue rodando como Alta**, por uma trava nossa: em Ultra apareciam manchas azuis. Sua escolha continua salva, e o F10 avisa.
- **Reflexos com ruído na chuva:** em piso molhado, os reflexos podem sair em manchas quebradas e pontos soltos. Visto com a Reconstrução de Raios desligada. Causa ainda não encontrada.
- **Rosto escuro com algumas maquiagens:** no salão, certas maquiagens deixam o rosto e as orelhas escuros e brilhantes, e uma personagem pode aparecer assim. Causa ainda não confirmada.
- **Sem ray tracing, ao ar livre:** imagem amarelada e clara demais debaixo de telhados, e poças que refletem pouco céu. Nos perfis Series S e Xbox 360, desligar o ray tracing pode não dar mais quadros.
- **Sombras quadriculadas** em algumas cenas externas: causa ainda não encontrada. Se acontecer, use **Reportar problema**.
- **Contorno em volta do personagem** com a geração de quadros da NVIDIA: use 2x fixo.
- **Voltar do mapa com geração de quadros:** a geração desliga no mapa e, na volta, engasga por um instante. Correção prevista para a próxima versão.

## Som e controle

- **Engasgos no som** em algumas cenas: causa ainda não encontrada. Se acontecer, use **Reportar problema**.
- **Som some ao ligar o DualSense no cabo:** pelo cabo, o controle vira uma saída de som do Windows, e o som do jogo pode ir para ela. No Windows, em Configurações > Sistema > Som, não deixe o DualSense como saída padrão.
- **DualSense só no controle:** pode sobrar eco da voz no PC.
- **Voz em português:** só há voz em inglês. A voz por IA aparece no lançador, mas travada: no teste, o motor ainda não reconheceu as falas das cenas.

## Placas, instalador e idiomas

- **AMD e Intel:** nada desta versão foi testado numa placa dessas marcas.
- **O instalador não é assinado:** o Windows pode avisar. Confira o SHA-256.
- Em alemão, francês, polonês, turco e chinês, parte dos textos do F10 aparece em inglês.
<!--/conhecidos-->

O que já foi corrigido está no [histórico](../CHANGELOG.md).
