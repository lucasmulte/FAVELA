# Problemas conhecidos

*[English version](KNOWN-ISSUES.md) · [Voltar ao início](../README.md)*

<!--conhecidos-->
Lista da versão **0.7.2**. Se você vir outro defeito, use **Reportar problema** no lançador.

Os defeitos de imagem e de som abaixo foram vistos com o motor anterior. Ainda não conferimos um por um no motor nativo.

- **A 0.7.1 e a 0.7.2 não foram abertas por nós no jogo antes de publicar.** Só rodamos os testes automáticos do código, e parte dos de imagem ficou de fora. Se algo der errado, use **Voltar à versão anterior**, em Configurações, ou instale a [0.7.0](https://github.com/lucasmulte/FAVELA/releases/tag/v0.7.0) por cima, e mande um relato.
- **Carro preto por um instante:** num teste nosso em 20/12, com uma versão anterior, dois carros perderam a textura, ficaram quase pretos e voltaram ao normal na hora. Aconteceu uma vez, ainda não sabemos a causa e não há conserto nesta versão. Se você vir, conte pelo **Reportar problema**.
- **Reflexos com ruído na chuva:** em piso molhado, os reflexos podem sair em manchas quebradas e pontos soltos. Visto com a Reconstrução de Raios desligada.
- **Rosto escuro com algumas maquiagens:** no salão, certas maquiagens deixam o rosto e as orelhas escuros e brilhantes, e uma personagem pode aparecer assim.
- **Luz tremendo à noite**, perto de lâmpadas e faróis. No motor de reserva há um possível conserto, desligado e ainda sem prova: **Sombra de faróis e postes mais firme**, em F10 > Experimentos.
- **Salvar causa um engasgo curto**, de um quadro.
- **A primeira preparação é longa:** o motor nativo prepara os shaders e os pipelines da sua placa antes da primeira partida, e isso leva de meia hora a algumas horas. Trocar de placa ou de driver, ou atualizar o FAVELA para uma versão com motor novo, pede outra.
- **Motor nativo em AMD e Intel:** ainda não foi testado nessas placas. Se ele não abrir, o lançador usa o motor anterior; conte pelo **Reportar problema**.
- **O Benchmark pode fechar o jogo logo no começo**, quando muda de lugar. Se acontecer, abra o jogo de novo pelo lançador e conte pelo **Reportar problema**.
- Os outros problemas conhecidos continuam: sem ray tracing, ao ar livre, a imagem fica amarelada debaixo de telhados; desligar o ray tracing pode não baixar o tempo de quadro nos perfis Series S e Xbox 360; sombras quadriculadas em algumas cenas; engasgos no som; eco da voz com o DualSense só no controle; voz do jogo só em inglês; parte dos textos do F10 em inglês nos outros idiomas.
<!--/conhecidos-->

O que já foi corrigido está no [histórico](../CHANGELOG.md).
